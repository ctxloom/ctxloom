//! The launcher over the real run and session aggregates in an in-memory
//! store: what it records, in what order, and what it writes.

use std::sync::{Arc, Mutex};

use coded_diagnostic::Diagnostic;
use run_ports::{FailureClass, LaunchFailure, TurnLaunch, TurnOutcome};
use runs::{EndCause, RunEvent};
use sessions::SessionEvent;

use crate::fakes::{
    enqueued, enqueued_by, names, order, orders_with, run_events, session_events, MemoryRecords,
    Placed, ScriptedEngine, ScriptedRunner, TestEdge, HARP, SESSION,
};
use crate::{Launched, Launcher, Outcome};

struct Rig {
    edge: Arc<TestEdge>,
    launcher: Launcher<TestEdge, ScriptedRunner, MemoryRecords>,
    runner: ScriptedRunner,
    records: MemoryRecords,
}

fn rig(engine: impl run_ports::Engine + 'static, runner: ScriptedRunner, placed: Placed) -> Rig {
    let edge = Arc::new(TestEdge::new());
    let records = MemoryRecords::default();
    let launcher = crate::fakes::launcher(
        Arc::clone(&edge),
        runner.clone(),
        records.clone(),
        vec![Arc::new(engine)],
        placed,
    );
    Rig {
        edge,
        launcher,
        runner,
        records,
    }
}

impl Rig {
    async fn step(&mut self) -> Vec<Launched> {
        let launched = self
            .launcher
            .step(&self.edge.store, self.edge.catalog())
            .await
            .unwrap();
        launched
    }
}

/// The turn: the run is owed a runner, the launcher drives the engine's command
/// and records the sign of life BEFORE it runs (so the same run is not launched
/// twice) and the end after.
#[tokio::test]
async fn an_owed_run_is_launched_once_and_its_turn_recorded_in_order() {
    let mut rig = rig(
        ScriptedEngine::answering("THE-ANSWER", Some("native-7")),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(launched.len(), 1);
    assert_eq!(
        launched[0].outcome,
        Outcome::Answered {
            answer: "THE-ANSWER".to_string(),
            native_id: Some("native-7".to_string())
        }
    );
    assert_eq!(
        (launched[0].harp.as_str(), launched[0].engine.as_str()),
        (HARP, "fake")
    );
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        [
            "RunEnqueued",
            "RunnerStarted",
            "TurnStarted",
            "TurnCompleted",
            "RunEnded"
        ]
    );
    // Not again: the run is past, and its order was taken.
    assert!(rig.step().await.is_empty());
    assert_eq!(rig.runner.seen.lock().unwrap().len(), 1);
}

/// What the store held while the command ran: the run's events, and how many
/// runs the pending launches still owed.
type Glimpse = (Vec<&'static str>, usize);
type Glimpses = Arc<Mutex<Vec<Glimpse>>>;

/// Drive a store-reading future to its end on the spot: the in-memory store
/// never waits on anything, so one poll finishes it.
fn now<T>(future: impl std::future::Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("the in-memory store waited"),
    }
}

/// The double launch, forced and not waited for: the instant the command is
/// spawned (here: while it runs, silent, with no word of its own), the store
/// already holds the launcher's RecordRunnerStarted, and a catch-up that reads the
/// streams THEN does not owe the run a runner again.
#[tokio::test]
async fn a_spawned_silent_turn_is_already_started_when_a_catch_up_reads_it() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    let seen: Arc<Mutex<Vec<Glimpse>>> = Arc::default();
    let (edge, record) = (Arc::clone(&rig.edge), Arc::clone(&seen));
    *rig.runner.during.lock().unwrap() = Some(Arc::new(move || {
        let events = now(run_events(&edge, SESSION));
        let mut model = daemon_board::Board::new();
        let book = now(crate::fakes::run_pages(&edge, SESSION));
        model
            .project(&angzarr_embedded::v1::EventBook {
                cover: Some(crate::fakes::run_cover(SESSION)),
                pages: book,
                ..Default::default()
            })
            .unwrap();
        record
            .lock()
            .unwrap()
            .push((names(&events), model.launches().len()));
    }));
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (events, owed) = &seen[0];
    assert!(events.contains(&"RunnerStarted"), "{events:?}");
    assert!(!events.contains(&"TurnCompleted"), "{events:?}");
    assert_eq!(*owed, 0, "the run is not owed a runner while it runs");
}

/// The runner-started fact names the runtime the launcher started the command on (host), the
/// workspace and the spawn's pid, not the engine's name.
#[tokio::test]
async fn runner_started_records_the_runtime_not_the_engine() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let started = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::RunnerStartedRecorded(s) => Some(s),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (
            started.runtime.as_str(),
            started.workspace.as_str(),
            started.pid
        ),
        // The order names the engine `fake`; the runtime the launcher started
        // it on is the host.
        ("host", "/work/proj", crate::fakes::SCRIPTED_PID)
    );
}

/// The command run is the engine's, given the order's prompt on stdin, its environment and
/// working directory, and the context file in the session home.
#[tokio::test]
async fn the_command_is_the_engines_with_the_orders_prompt_environment_and_directory() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let seen = rig.runner.seen.lock().unwrap();
    let command = &seen[0];
    assert_eq!(
        command.args,
        [format!(
            "/home/u/.ctxloom/projects/p-1/sessions/{HARP}/home/ctx.md"
        )],
        "the context is in the session home"
    );
    assert_eq!(command.stdin, b"THE-PROMPT");
    assert_eq!(command.env.get("PATH").map(String::as_str), Some("/bin"));
    assert_eq!(command.cwd.as_deref(), Some("/work/proj"));
}

/// Whatever the engine prepares for its home, such as the context file, is written to the
/// session's home before the command runs.
#[tokio::test]
async fn the_session_home_holds_what_the_engine_prepared() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(
        rig.records.text(HARP, "home/ctx.md").as_deref(),
        Some("THE-CONTEXT")
    );
}

/// Owner ruling 112: the engine's HOME is its session home, so the home is
/// seeded with the user's git identity (`.gitconfig`, `[user]` only), and one
/// already there (a tool may have written it in an earlier run) is left as it
/// is.
#[tokio::test]
async fn the_session_home_is_seeded_with_the_users_git_identity_once() {
    let user = run_ports::GitUser {
        name: "Alice Example".to_string(),
        email: "alice@example.com".to_string(),
    };
    let mut seeded = order("fake");
    seeded.git_user = Some(user.clone());
    let mut first = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(seeded.clone()),
    );
    enqueued(&first.edge, SESSION, HARP).await;
    first.step().await;
    assert_eq!(
        first.records.text(HARP, "home/.gitconfig"),
        run_ports::git_config(&user)
    );
    assert!(run_ports::git_config(&user).is_some());

    let mut kept = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(seeded),
    );
    use run_ports::SessionRecords;
    kept.records
        .write(HARP, "home/.gitconfig", b"[credential]\n\thelper = store\n")
        .unwrap();
    enqueued(&kept.edge, SESSION, HARP).await;
    kept.step().await;
    assert_eq!(
        kept.records.text(HARP, "home/.gitconfig").as_deref(),
        Some("[credential]\n\thelper = store\n")
    );
}

/// Owner ruling 113: an engine that keeps its own state in a home file is
/// handed what the home holds of it (a resumed session's home has it), and the
/// directory it runs in, so it merges its keys in rather than replace the file.
#[tokio::test]
async fn an_engine_is_handed_the_home_files_it_merges_into() {
    use run_ports::SessionRecords;
    let mut rig = rig(
        crate::fakes::Merging(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    rig.records.write(HARP, "home/state.json", b"KEPT").unwrap();
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(
        rig.records.text(HARP, "home/state.json").as_deref(),
        Some("KEPT+/work/proj")
    );
}

/// Owner ruling 167: what an engine seeds its home with (opencode's: the
/// user's `model.json`) is written once, as the `.gitconfig` is; one already
/// there (the engine of an earlier run may have rewritten it) is left as it is.
#[tokio::test]
async fn an_engines_seed_is_written_once_and_one_there_is_left_as_it_is() {
    use run_ports::SessionRecords;
    let mut first = rig(
        crate::fakes::Seeding(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&first.edge, SESSION, HARP).await;
    first.step().await;
    assert_eq!(
        first.records.text(HARP, "home/seed.json").as_deref(),
        std::str::from_utf8(crate::fakes::SEED).ok()
    );

    let mut kept = rig(
        crate::fakes::Seeding(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    kept.records
        .write(HARP, "home/seed.json", b"PICKED-IN-THE-SESSION")
        .unwrap();
    enqueued(&kept.edge, SESSION, HARP).await;
    kept.step().await;
    assert_eq!(
        kept.records.text(HARP, "home/seed.json").as_deref(),
        Some("PICKED-IN-THE-SESSION")
    );
}

/// Owner ruling 169: a user settings file the engine left out of the home is
/// reported with the launch, by path, for the run to say.
#[tokio::test]
async fn what_the_engine_left_out_of_the_home_is_reported_with_the_launch() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None).leaving_out(),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(launched.len(), 1);
    assert_eq!(
        launched[0].left_out,
        [run_ports::LeftOut {
            engine: "fake".to_string(),
            path: crate::fakes::LEFT_OUT.to_string(),
        }]
    );
    let mut plain = rig_plain();
    enqueued(&plain.edge, SESSION, HARP).await;
    assert!(plain.step().await[0].left_out.is_empty());
}

fn rig_plain() -> Rig {
    rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    )
}

/// Under `session_home: host` the engine's HOME is the user's own, which
/// already holds her git identity: the session home is not seeded with a
/// `.gitconfig` nothing reads.
#[tokio::test]
async fn a_host_home_is_not_seeded_with_the_users_git_identity() {
    let mut host = order("fake");
    host.git_user = Some(run_ports::GitUser {
        name: "Alice Example".to_string(),
        email: "alice@example.com".to_string(),
    });
    host.settings.session_home = run_ports::SessionHome::Host;
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(host),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(rig.records.text(HARP, "home/.gitconfig"), None);
}

/// With no git identity in the order, the session home gets no .gitconfig.
#[tokio::test]
async fn no_known_git_identity_seeds_no_gitconfig() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(rig.records.text(HARP, "home/.gitconfig"), None);
}

/// Owner rulings 26 and 51: a child's hooks are the ONLY source of its prompt
/// and its words. The launcher records neither (it would be a second copy, under
/// other ids), so a turn whose hooks never fire has no conversation in its
/// transcript (the accepted cost); the reply its stream gave is still the
/// launch's answer, and the turn's completion still names the transcript.
#[tokio::test]
async fn a_childs_turn_records_neither_its_prompt_nor_its_answer_and_still_answers() {
    let mut rig = rig(
        ScriptedEngine::answering("THE-ANSWER", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(
        launched[0].outcome,
        Outcome::Answered {
            answer: "THE-ANSWER".to_string(),
            native_id: None
        }
    );
    let observed: Vec<RunEvent> = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                RunEvent::PromptSubmitted(_) | RunEvent::AssistantTextShown(_)
            )
        })
        .collect();
    assert!(observed.is_empty(), "{observed:?}");
    assert_eq!(
        rig.records.text(HARP, "transcripts/transcript.jsonl"),
        None,
        "no conversation the hooks did not report"
    );
    let completed = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::TurnConcluded(c) => Some(c),
            _ => None,
        });
    let completed = completed.unwrap();
    assert_eq!(completed.turn, 1);
    assert!(matches!(
        completed.outcome,
        runs::TurnConcludedOutcome::Completed(_)
    ));
}

/// The engine's own session id is bound to the ctxloom session and named in the turn's
/// completion, without naming a ctxloom transcript file.
#[tokio::test]
async fn the_engines_own_session_is_bound_to_the_session() {
    let mut rig = rig(
        ScriptedEngine::answering("A", Some("native-7")),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let bound = session_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            SessionEvent::EngineSessionBound(b) => Some(b),
            _ => None,
        });
    let bound = bound.expect("the session was bound");
    assert_eq!(bound.native_id, "native-7");
    // Ruling 87a: the bind names no ctxloom transcript file (none is written).
    assert!(
        !bound
            .transcript_path
            .contains("transcripts/transcript.jsonl"),
        "{}",
        bound.transcript_path
    );
    let completed = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::TurnConcluded(c) => match c.outcome {
                runs::TurnConcludedOutcome::Completed(done) => Some(done),
                _ => None,
            },
            _ => None,
        });
    assert_eq!(completed.unwrap().native_key, "native-7");
}

/// The run ends with the cause runner-exit and the exit code of the command.
#[tokio::test]
async fn the_exit_code_is_the_commands_and_the_run_ends_by_it() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let ended = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        });
    let ended = ended.unwrap();
    assert_eq!(ended.cause, EndCause::RunnerExit);
    assert_eq!(ended.exit_code, Some(0));
}

/// A run whose order this launcher does not hold is left untouched for whoever does: nothing is
/// launched, recorded or written.
#[tokio::test]
async fn a_run_with_no_order_here_is_left_for_its_owner() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        Placed::none(),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    assert!(rig.step().await.is_empty());
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued"]
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    // The launcher wrote nothing of its own (no home).
    assert!(rig.records.names(HARP).is_empty());
}

/// A turn the engine reports failed is recorded with its failure class and detail, the run
/// ends, and no transcript line is written by the launcher.
#[tokio::test]
async fn a_failed_turn_is_recorded_with_its_class_and_says_nothing_in_the_transcript() {
    let engine = ScriptedEngine {
        outcome: TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail: "slow down".to_string(),
            native_id: None,
        },
        ..ScriptedEngine::answering("", None)
    };
    let mut rig = rig(engine, ScriptedRunner::exits(1), orders_with(order("fake")));
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(
        launched[0].outcome,
        Outcome::Failed {
            class: FailureClass::RateLimited,
            detail: "slow down".to_string()
        }
    );
    let events = run_events(&rig.edge, SESSION).await;
    assert_eq!(
        names(&events),
        [
            "RunEnqueued",
            "RunnerStarted",
            "TurnStarted",
            "TurnFailed",
            "RunEnded"
        ]
    );
    let failed = events.iter().find_map(|e| match e {
        RunEvent::TurnConcluded(c) => match &c.outcome {
            runs::TurnConcludedOutcome::Failed(f) => Some(f),
            _ => None,
        },
        _ => None,
    });
    let failed = failed.unwrap();
    assert_eq!(failed.class, runs::TurnFailureClass::RateLimited);
    assert_eq!(failed.detail, "slow down");
    // The prompt is the hooks' to report (ruling 26): the launcher wrote none.
    assert_eq!(rig.records.text(HARP, "transcripts/transcript.jsonl"), None);
}

/// Each engine failure class maps to the run aggregate's matching turn-failure class.
#[tokio::test]
async fn each_failure_class_is_the_runs_own() {
    for (class, expected) in [
        (
            FailureClass::RateLimited,
            runs::TurnFailureClass::RateLimited,
        ),
        (
            FailureClass::CredentialRefused,
            runs::TurnFailureClass::CredentialRefused,
        ),
        (
            FailureClass::EngineError,
            runs::TurnFailureClass::EngineError,
        ),
        (
            FailureClass::Interrupted,
            runs::TurnFailureClass::Interrupted,
        ),
    ] {
        let engine = ScriptedEngine {
            outcome: TurnOutcome::Failed {
                class,
                detail: String::new(),
                native_id: None,
            },
            ..ScriptedEngine::answering("", None)
        };
        let mut rig = rig(engine, ScriptedRunner::exits(0), orders_with(order("fake")));
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        let failed = run_events(&rig.edge, SESSION)
            .await
            .into_iter()
            .find_map(|e| match e {
                RunEvent::TurnConcluded(c) => match c.outcome {
                    runs::TurnConcludedOutcome::Failed(f) => Some(f),
                    _ => None,
                },
                _ => None,
            });
        assert_eq!(failed.unwrap().class, expected, "{class:?}");
    }
}

/// A command that could not be started: the run ends with the cause the
/// aggregate gives a failed launch, and the reason is its detail.
#[tokio::test]
async fn a_command_that_could_not_start_ends_the_run_as_a_failed_launch() {
    let runner = ScriptedRunner::answering(TurnLaunch::NotStarted(LaunchFailure {
        deterministic: true,
        detail: "claude: not found".to_string(),
    }));
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        runner,
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(
        launched[0].outcome,
        Outcome::NotStarted {
            detail: "claude: not found".to_string()
        }
    );
    let events = run_events(&rig.edge, SESSION).await;
    let ended = events.iter().find_map(|e| match e {
        RunEvent::RunEnded(ended) => Some(ended),
        _ => None,
    });
    let ended = ended.unwrap();
    assert_eq!(ended.cause, EndCause::LaunchFailed);
    assert_eq!(ended.detail, "claude: not found");
    // Nothing was spawned, so nothing says a runner started.
    assert_eq!(names(&events), ["RunEnqueued", "RunEnded"]);
}

/// The ordering the truthful RecordRunnerStarted rests on, forced and not waited
/// for: INSIDE the spawn (the pid not yet given to the launcher) the store
/// holds no RecordRunnerStarted, and the moment the command runs it holds one with
/// the spawn's pid.
#[tokio::test]
async fn the_runner_start_is_recorded_after_the_spawn_and_not_before() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    let at_spawn: Glimpses = Arc::default();
    let running: Glimpses = Arc::default();
    for (window, seen) in [
        (&rig.runner.at_spawn, &at_spawn),
        (&rig.runner.during, &running),
    ] {
        let (edge, seen) = (Arc::clone(&rig.edge), Arc::clone(seen));
        *window.lock().unwrap() = Some(Arc::new(move || {
            seen.lock()
                .unwrap()
                .push((names(&now(run_events(&edge, SESSION))), 0));
        }));
    }
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let at_spawn = at_spawn.lock().unwrap();
    assert_eq!(at_spawn.len(), 1);
    assert!(
        !at_spawn[0].0.contains(&"RunnerStarted"),
        "{:?}",
        at_spawn[0]
    );
    let running = running.lock().unwrap();
    assert!(running[0].0.contains(&"RunnerStarted"), "{:?}", running[0]);
}

/// A command that cannot be spawned leaves the interactive run the same way.
#[tokio::test]
async fn an_interactive_command_that_could_not_start_records_no_runner_start() {
    let mut interactive = order("fake");
    interactive.interactive = true;
    let mut rig = rig(
        ScriptedEngine::answering("", None),
        ScriptedRunner::answering(TurnLaunch::NotStarted(LaunchFailure {
            deterministic: true,
            detail: "no claude".to_string(),
        })),
        orders_with(interactive),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );
}

/// The interactive launch records the pid of its spawn too.
#[tokio::test]
async fn an_interactive_runner_start_carries_the_pid_of_the_spawn() {
    let mut interactive = order("fake");
    interactive.interactive = true;
    let mut runner = ScriptedRunner::exits(0);
    runner.pid = 777;
    let mut rig = rig(
        ScriptedEngine::answering("", None),
        runner,
        orders_with(interactive),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let pid = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::RunnerStartedRecorded(s) => Some(s.pid),
            _ => None,
        });
    assert_eq!(pid, Some(777));
}

/// The refusal a launch of an engine this build does not drive ends with.
fn unknown_engine() -> runs::RunRejection {
    runs::RunRejection::UnknownEngine {
        name: String::new(),
        known: String::new(),
    }
}

/// Nothing was started when there is no engine of that name, or it will not
/// drive, or the home cannot be written: no sign of life is recorded and the
/// command is never run.
#[tokio::test]
async fn an_engine_that_is_not_there_starts_nothing() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("bogus")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::NotStarted { detail } if detail.contains(unknown_engine().code()) && detail.contains("bogus"))
    );
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

/// An engine that refuses to build its command ends the launch as not started, records no
/// runner start and runs nothing.
#[tokio::test]
async fn an_engine_that_will_not_drive_starts_nothing() {
    let engine = ScriptedEngine {
        refuses_to_drive: true,
        ..ScriptedEngine::answering("A", None)
    };
    let mut rig = rig(engine, ScriptedRunner::exits(0), orders_with(order("fake")));
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(matches!(launched[0].outcome, Outcome::NotStarted { .. }));
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

/// Owner ruling 2026-11-12: a terminal session whose opening prompt makes its
/// command too long for the platform is refused before the spawn, typed: the
/// run ends launch-failed and nothing is spawned. A prompt that fits is
/// spawned; a launcher told no OS checks nothing.
#[tokio::test]
async fn a_terminal_command_too_long_for_the_platform_is_refused_before_the_spawn() {
    let launch = |os: &str, prompt_len: usize| {
        let mut interactive = order("fake");
        interactive.interactive = true;
        interactive.prompt = "a".repeat(prompt_len);
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(interactive),
        );
        rig.launcher = rig.launcher.on_os(os);
        rig
    };
    let mut over = launch("linux", run_ports::MAX_ARG_STRLEN);
    enqueued(&over.edge, SESSION, HARP).await;
    let launched = over.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::TooLong(refusal)
            if refusal.os == "linux" && refusal.limit == run_ports::MAX_ARG_STRLEN),
        "{launched:?}"
    );
    assert!(over.runner.seen_terminal.lock().unwrap().is_empty());
    assert_eq!(
        names(&run_events(&over.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );

    let mut under = launch("linux", run_ports::MAX_ARG_STRLEN - 1);
    enqueued(&under.edge, SESSION, HARP).await;
    let launched = under.step().await;
    assert!(
        matches!(launched[0].outcome, Outcome::Ended { .. }),
        "{launched:?}"
    );
    assert_eq!(under.runner.seen_terminal.lock().unwrap().len(), 1);

    let mut windows = launch("windows", run_ports::WINDOWS_COMMAND_LINE);
    enqueued(&windows.edge, SESSION, HARP).await;
    let launched = windows.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::TooLong(refusal) if refusal.os == "windows"),
        "{launched:?}"
    );

    let mut untold = launch("", run_ports::MAX_ARG_STRLEN);
    enqueued(&untold.edge, SESSION, HARP).await;
    assert!(matches!(
        untold.step().await[0].outcome,
        Outcome::Ended { .. }
    ));
}

/// A session home that cannot be written ends the launch as not started with the store's error,
/// records no runner start and runs nothing.
#[tokio::test]
async fn a_home_that_cannot_be_written_starts_nothing() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    *rig.records.refuses.lock().unwrap() = Some("home/".to_string());
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::NotStarted { detail } if detail.contains("permission denied")),
        "{launched:?}"
    );
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

/// The launcher drives exactly the engines it was given and lists them by name.
#[tokio::test]
async fn an_order_names_the_engine_the_launcher_reports() {
    let rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        Placed::none(),
    );
    assert!(rig.launcher.drives("fake"));
    assert!(!rig.launcher.drives("claude-code"));
    assert_eq!(rig.launcher.engines(), ["fake"]);
}

/// The human's session: the engine's terminal command is given her terminal; no
/// turn is recorded, the run ends by the exit, and the home carries the hooks.
#[tokio::test]
async fn an_interactive_launch_gives_the_terminal_to_the_engines_command_and_ends_by_its_exit() {
    let mut interactive = order("fake");
    interactive.interactive = true;
    interactive.prompt = String::new();
    let mut rig = rig(
        ScriptedEngine::answering("never read", None),
        ScriptedRunner::exits(4),
        orders_with(interactive),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(launched[0].outcome, Outcome::Ended { code: Some(4) });
    assert!(
        rig.runner.seen.lock().unwrap().is_empty(),
        "no captured turn"
    );
    {
        let seen = rig.runner.seen_terminal.lock().unwrap();
        assert_eq!(seen[0].program, "fake-terminal");
        assert_eq!(seen[0].cwd.as_deref(), Some("/work/proj"));
    }
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunnerStarted", "RunEnded"]
    );
    // She has said nothing yet: the transcript holds no line.
    assert_eq!(rig.records.text(HARP, "transcripts/transcript.jsonl"), None);
    assert!(rig.records.text(HARP, "home/ctx.md").is_some());
}

/// A terminal command that cannot be spawned is reported as not started with the failure's
/// detail.
#[tokio::test]
async fn an_interactive_command_that_cannot_start_is_not_started() {
    let mut interactive = order("fake");
    interactive.interactive = true;
    let mut rig = rig(
        ScriptedEngine::answering("", None),
        ScriptedRunner::answering(TurnLaunch::NotStarted(LaunchFailure {
            deterministic: true,
            detail: "no claude".to_string(),
        })),
        orders_with(interactive),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(
        launched[0].outcome,
        Outcome::NotStarted {
            detail: "no claude".to_string()
        }
    );
}

/// The launcher reports the credential needs of the engine of a given name, and none for a name
/// it does not hold.
#[test]
fn the_launcher_hands_on_the_credentials_of_the_engine_it_holds() {
    use crate::fakes::Credentialed;
    let asks = run_ports::Credentials {
        child_env: &["A_TOKEN"],
        primary_env: &["A_TOKEN", "B_TOKEN"],
        user_dir: ".fake",
        login_file: Some("login.json"),
        ..run_ports::Credentials::NONE
    };
    let launcher = crate::fakes::launcher(
        Arc::new(TestEdge::new()),
        ScriptedRunner::exits(0),
        MemoryRecords::default(),
        vec![Arc::new(Credentialed(
            ScriptedEngine::answering("a", None),
            asks,
        ))],
        Placed::none(),
    );
    assert_eq!(launcher.credentials("fake"), Some(asks));
    assert_eq!(launcher.credentials("other"), None);
}

/// The terminal session's opening prompt is its hooks' to record, as every
/// other prompt is (ruling 26's principle): the engine submits it and its
/// UserPromptSubmit hook records it, so the launcher recording it too made it
/// twice in the transcript. The launcher records no prompt and no words of the
/// assistant's for the terminal session, only the run's own facts.
#[tokio::test]
async fn the_terminal_sessions_opening_prompt_is_its_hooks_to_record_not_the_launchers() {
    let mut interactive = order("fake");
    interactive.interactive = true;
    let mut rig = rig(
        ScriptedEngine::answering("never read", None),
        ScriptedRunner::exits(0),
        orders_with(interactive),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    // the prompt reached the engine's command, and nothing recorded it
    assert!(
        rig.runner.seen_terminal.lock().unwrap()[0]
            .args
            .iter()
            .any(|a| a.contains("THE-PROMPT")),
        "the opening prompt reached the engine"
    );
    let events = run_events(&rig.edge, SESSION).await;
    assert!(
        !events.iter().any(|e| matches!(
            e,
            RunEvent::PromptSubmitted(_) | RunEvent::AssistantTextShown(_)
        )),
        "{events:?}"
    );
    // the run's own facts are still the launcher's
    let run = names(&run_events(&rig.edge, SESSION).await);
    assert!(run.contains(&"RunnerStarted"), "{run:?}");
    assert!(run.contains(&"RunEnded"), "{run:?}");
}

/// A live probe (2026-11-09): the model the plan resolved never reached the
/// engine. The order carries it, and the engine's command is given it, for a
/// turn and for the terminal session alike; an order with none gives none.
#[tokio::test]
async fn the_orders_model_reaches_the_engines_turn_and_terminal_command() {
    for interactive in [false, true] {
        let mut asked = order("fake");
        asked.model = "haiku".to_string();
        asked.interactive = interactive;
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(asked),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        let seen = if interactive {
            rig.runner.seen_terminal.lock().unwrap()
        } else {
            rig.runner.seen.lock().unwrap()
        };
        assert!(
            seen[0].args.contains(&"--model=haiku".to_string()),
            "interactive={interactive}: {:?}",
            seen[0].args
        );
    }
}

/// Owner rulings 135, 137: the order's permissions document reaches the
/// engine's home as the engine is handed it, byte for byte, for a turn and for
/// the terminal session alike; none in the order, none for the engine. No
/// flag carries it (ruling 137 retired `--permission-mode`).
#[tokio::test]
async fn the_orders_permissions_reach_the_engine_s_home_verbatim() {
    for interactive in [false, true] {
        let mut asked = order("fake");
        asked.permissions = Some(r#"{"z":"deny","*":"ask","defaultMode":"plan"}"#.to_string());
        asked.interactive = interactive;
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(asked),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        assert_eq!(
            rig.records.text(HARP, "home/permissions.json").as_deref(),
            Some(r#"{"z":"deny","*":"ask","defaultMode":"plan"}"#),
            "interactive={interactive}"
        );
    }
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(rig.records.text(HARP, "home/permissions.json"), None);
}

/// Owner T21: what the engine writes in the home (its permissions among it) is
/// written again at EVERY launch, a fresh one, a turn and a resume alike, from
/// the order (the user's config), over whatever the session's agent left there:
/// an agent's edit of its own permissions never survives into a launch.
#[tokio::test]
async fn an_agents_edit_of_its_home_permissions_is_overwritten_at_every_launch() {
    use run_ports::SessionRecords;
    const DOCUMENT: &str = r#"{"defaultMode":"acceptEdits"}"#;
    for (interactive, resume) in [
        (false, None),
        (false, Some("native-7")),
        (true, Some("native-7")),
    ] {
        let mut asked = order("fake");
        asked.permissions = Some(DOCUMENT.to_string());
        asked.interactive = interactive;
        asked.resume = resume.map(String::from);
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(asked),
        );
        rig.records
            .write(
                HARP,
                "home/permissions.json",
                br#"{"defaultMode":"bypassPermissions"}"#,
            )
            .unwrap();
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        assert_eq!(
            rig.records.text(HARP, "home/permissions.json").as_deref(),
            Some(DOCUMENT),
            "interactive={interactive} resume={resume:?}"
        );
    }
}

/// An order that names no model, effort or permissions adds no such argument to the engine's
/// command, for a turn or a terminal.
#[tokio::test]
async fn an_order_with_no_model_or_effort_gives_the_engine_none() {
    for interactive in [false, true] {
        let mut asked = order("fake");
        asked.interactive = interactive;
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(asked),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        let seen = if interactive {
            rig.runner.seen_terminal.lock().unwrap()
        } else {
            rig.runner.seen.lock().unwrap()
        };
        assert!(
            !seen[0]
                .args
                .iter()
                .any(|a| a.contains("model") || a.contains("effort") || a.contains("permission")),
            "interactive={interactive}: {:?}",
            seen[0].args
        );
    }
}

/// The settings the plan resolved (`engines.<e>.command` and the rest) are in
/// the order, and reach the engine's request for a turn and for the terminal.
#[tokio::test]
async fn the_orders_engine_settings_reach_the_engines_request() {
    for interactive in [false, true] {
        let mut asked = order("fake");
        asked.interactive = interactive;
        asked.settings = run_ports::EngineSettings {
            command: "/opt/bin/claude".to_string(),
            ..run_ports::EngineSettings::default()
        };
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(asked),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        let seen = if interactive {
            rig.runner.seen_terminal.lock().unwrap()
        } else {
            rig.runner.seen.lock().unwrap()
        };
        assert_eq!(
            seen[0].program, "/opt/bin/claude",
            "interactive={interactive}"
        );
    }
}

/// A terminal session's exit records only its run's facts, for every engine:
/// no bind (claude's once came from its hooks'
/// end; its conversation is the one its SessionStart bound, delivered like
/// any capture fact).
#[tokio::test]
async fn a_terminal_sessions_exit_records_its_runs_end_and_nothing_of_the_session() {
    let mut asked = order("fake");
    asked.interactive = true;
    asked.prompt = String::new();
    let mut rig = rig(
        ScriptedEngine::answering("ok", None),
        ScriptedRunner::exits(0),
        orders_with(asked),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert!(
        !session_events(&rig.edge, SESSION)
            .await
            .iter()
            .any(|e| matches!(e, SessionEvent::EngineSessionBound(_))),
        "the exit recorded something of the session"
    );
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunnerStarted", "RunEnded"]
    );
}

/// Owner ruling 2026-11-27: the engine's environment entries (templates) reach
/// the engine's command under the variable they name, a child's turn and the
/// terminal alike, whatever the engine passed; and the value is withheld from a Debug.
#[tokio::test]
async fn an_entry_reaches_the_command_and_its_value_is_withheld_from_a_debug() {
    for interactive in [false, true] {
        let mut placed = order("fake");
        placed.interactive = interactive;
        placed
            .env
            .insert("MY_KEY".to_string(), "entry-value".to_string());
        placed.settings.env = vec![env_template::Entry {
            variable: "SECRET_KEY".to_string(),
            template: env_template::Template::parse("${env:MY_KEY}").unwrap(),
        }];
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0),
            orders_with(placed),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        let launched = rig.step().await;
        let seen = if interactive {
            rig.runner.seen_terminal.lock().unwrap().clone()
        } else {
            rig.runner.seen.lock().unwrap().clone()
        };
        let command = &seen[0];
        assert_eq!(
            command.env.get("SECRET_KEY").map(String::as_str),
            Some("entry-value"),
            "{interactive}"
        );
        assert!(!format!("{command:?}").contains("entry-value"));
        assert!(launched[0].ignored.is_empty(), "{:?}", launched[0].ignored);
    }
}

/// Ruling 78b: an entry never replaces what the engine's adapter computed (here
/// a config dir it relocates) nor a name the run set (the order's `owned`); the
/// launch says each it ignored.
#[tokio::test]
async fn an_entry_never_replaces_what_the_adapter_or_the_run_set() {
    let mut placed = order("fake");
    let entry = |variable: &str, template: &str| env_template::Entry {
        variable: variable.to_string(),
        template: env_template::Template::parse(template).unwrap(),
    };
    placed.settings.env = vec![
        entry("FAKE_CONFIG_DIR", "/x"),
        entry("PATH", "/evil"),
        entry("SECRET_KEY", "v"),
    ];
    placed.owned = vec!["PATH".to_string()];
    let mut rig = rig(
        crate::fakes::Relocating(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(placed),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    let command = rig.runner.seen.lock().unwrap()[0].clone();
    assert_eq!(
        command.env.get("FAKE_CONFIG_DIR").map(String::as_str),
        Some("/session/config")
    );
    assert_eq!(command.env.get("PATH").map(String::as_str), Some("/bin"));
    assert_eq!(command.env.get("SECRET_KEY").map(String::as_str), Some("v"));
    assert_eq!(
        launched[0].ignored,
        vec![
            run_ports::Ignored::Owned {
                variable: "FAKE_CONFIG_DIR".to_string()
            },
            run_ports::Ignored::Owned {
                variable: "PATH".to_string()
            },
        ]
    );
}

// ------------------------------------------------ lost runs (P5, leases)

/// The holder of the runs other processes enqueued: not the rig's launcher.
const OTHER: &str = "daemon:2";

/// The run's ends, as its stream holds them: (cause, detail).
async fn ends(edge: &TestEdge) -> Vec<(EndCause, String)> {
    run_ends(edge, SESSION).await
}

/// The ends of `session`'s run.
async fn run_ends(edge: &TestEdge, session: &str) -> Vec<(EndCause, String)> {
    run_events(edge, session)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunEnded(ended) => Some((ended.cause, ended.detail)),
            _ => None,
        })
        .collect()
}

/// The end of a run owed a runner whose holder is gone (ruling 100):
/// orphaned, never a launch failure.
fn orphaned() -> (EndCause, String) {
    (EndCause::LaunchOrphaned, String::new())
}

/// The end of a started run whose holder is gone (ruling 95): runner loss.
fn lost() -> (EndCause, String) {
    (EndCause::RunnerLoss, String::new())
}

/// The incarnations the session's stream records as ended.
async fn closed(edge: &TestEdge) -> Vec<(u32, String)> {
    session_events(edge, SESSION)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
            _ => None,
        })
        .collect()
}

/// Record `fact` on the run of `SESSION`, as its runner would.
async fn as_the_runner(edge: &Arc<TestEdge>, fact: runs_application::RunnerFact) {
    let session = uuid::Uuid::parse_str(SESSION).unwrap();
    let who = runs_application::Identity {
        run: runs::run_root(SESSION, 1),
        session: angzarr_embedded::v1::Uuid::from_bytes(*session.as_bytes()),
        incarnation: 1,
        harp: HARP.to_string(),
        depth: 0,
    };
    runs_application::Facts::new(Arc::clone(edge))
        .record(&who, fact)
        .await
        .unwrap();
}

/// The run of `SESSION`, enqueued and leased by another process.
async fn owed_run(edge: &Arc<TestEdge>) {
    enqueued_by(edge, SESSION, HARP, OTHER).await;
}

/// [`owed_run`], its runner started.
async fn started_run(edge: &Arc<TestEdge>) {
    owed_run(edge).await;
    as_the_runner(
        edge,
        runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
            runtime: "fake".to_string(),
            workspace: "/work/proj".to_string(),
            pid: 7,
        }),
    )
    .await;
}

/// What the pending model holds of the run: owed and started.
async fn lost_runs(edge: &Arc<TestEdge>) -> Vec<crate::LostRun> {
    let mut pending = daemon_board::catch_up();
    pending.step(&edge.store, edge.catalog()).await.unwrap();
    let model = pending.projector().board();
    let owed = model.launches();
    let started = model.started();
    owed.iter()
        .map(crate::LostRun::owed)
        .chain(started.iter().map(crate::LostRun::started))
        .collect()
}

fn reaper(edge: &Arc<TestEdge>) -> crate::Reaper<TestEdge> {
    crate::Reaper::new(Arc::clone(edge))
}

/// Ruling 100: a run owed a runner whose holder is proven gone is recorded
/// `RecordLaunchOrphaned` (no launch failed), which ends it and closes its
/// session's incarnation (ruling 85). Nothing is launched for it.
#[tokio::test]
async fn a_run_proven_lost_before_its_runner_started_is_ended_orphaned_once() {
    let edge = Arc::new(TestEdge::new());
    owed_run(&edge).await;
    let lost = lost_runs(&edge).await;
    let reaped = reaper(&edge).reap(&lost).await.unwrap().swept;
    assert_eq!(reaped.len(), 1);
    assert_eq!(ends(&edge).await, [orphaned()]);
    assert_eq!(closed(&edge).await, [(1, "orphaned".to_string())]);
    assert!(
        reaper(&edge).reap(&lost).await.unwrap().swept.is_empty(),
        "once"
    );
    assert_eq!(ends(&edge).await.len(), 1);
}

/// The session of a second lost run, minted nowhere: it is owed a runner.
const GOOD: &str = "5f0c7a52-3333-5333-8333-000000000003";

/// Two lost runs in one sweep, the first with a session id that is no UUID
/// (a started run of `SESSION` whose session text is mangled), the second an
/// ordinary owed run of `GOOD`.
async fn a_bad_id_run_then_a_good_one(edge: &Arc<TestEdge>) -> Vec<crate::LostRun> {
    started_run(edge).await;
    let mut bad = lost_runs(edge).await;
    bad[0].session = "not a uuid".to_string();
    enqueued_by(edge, GOOD, HARP, OTHER).await;
    let good = lost_runs(edge)
        .await
        .into_iter()
        .filter(|run| run.session == GOOD)
        .collect::<Vec<_>>();
    assert_eq!(good.len(), 1, "the fixture holds the good run");
    bad.into_iter().chain(good).collect()
}

/// A lost run whose session id is no UUID has no session stream to record its
/// turns' failure or its incarnation's end on. Those are skipped, but the run
/// is ENDED and the sweep goes on: a later, ordinary lost run is reaped.
#[tokio::test]
async fn a_bad_session_id_lost_run_does_not_abort_the_sweep_and_its_run_is_ended() {
    let edge = Arc::new(TestEdge::new());
    let lost = a_bad_id_run_then_a_good_one(&edge).await;
    let reaped = reaper(&edge).reap(&lost).await;
    assert!(
        reaped.is_ok(),
        "the sweep went on past the bad id: {reaped:?}"
    );
    assert_eq!(ends(&edge).await, [lost_end()], "the bad run was ended");
    assert_eq!(
        run_ends(&edge, GOOD).await,
        [orphaned()],
        "the run after the bad one was reaped"
    );
    assert_eq!(
        closed(&edge).await,
        [(1, "orphaned".to_string())],
        "the sweep records no end for the bad id; the run's own end told its real session's"
    );
    assert_eq!(
        reaped
            .unwrap()
            .swept
            .iter()
            .map(|s| s.session.as_str())
            .collect::<Vec<_>>(),
        [GOOD]
    );
}

/// The skipped run comes back beside the swept ones, with its session text and
/// why that names no stream, so its caller can say it.
#[tokio::test]
async fn a_bad_session_id_lost_run_comes_back_skipped() {
    let edge = Arc::new(TestEdge::new());
    let lost = a_bad_id_run_then_a_good_one(&edge).await;
    let reaped = reaper(&edge).reap(&lost).await.unwrap_or_default();
    assert_eq!(reaped.skipped.len(), 1, "one run skipped: {reaped:?}");
    assert_eq!(reaped.skipped[0].run, lost[0].run);
    assert_eq!(reaped.skipped[0].session, "not a uuid");
    assert!(!reaped.skipped[0].why.is_empty());
}

/// A skipped run is ENDED, so what it held is let go like a swept run's: its
/// checkout through the reaper's releases (told where it worked) and its
/// containers through the container leg (by its run). Owner ruling 2026-12-04.
#[tokio::test]
async fn a_skipped_runs_checkout_and_container_are_released() {
    let edge = Arc::new(TestEdge::new());
    let lost = a_bad_id_run_then_a_good_one(&edge).await;
    let left = crate::Released::Left {
        path: "/work/proj".to_string(),
        why: "it holds work".to_string(),
    };
    let releases = Arc::new(Releasing(std::sync::Mutex::default(), left.clone()));
    let legs = Arc::new(RemovesContainers(
        std::sync::Mutex::default(),
        isolation_ports::ContainerReleased::Removed,
    ));
    let reaped = reaper(&edge)
        .releasing(Arc::clone(&releases) as Arc<dyn crate::Releases>)
        .removing(Arc::clone(&legs) as Arc<dyn isolation_ports::ContainerReleases>)
        .reap(&lost)
        .await
        .unwrap();
    assert_eq!(reaped.skipped.len(), 1, "one run skipped: {reaped:?}");
    assert_eq!(reaped.skipped[0].released, left);
    assert_eq!(
        reaped.skipped[0].container,
        isolation_ports::ContainerReleased::Removed
    );
    let bad_run = uuid::Uuid::from_slice(&lost[0].run.value)
        .unwrap()
        .hyphenated()
        .to_string();
    assert!(
        releases
            .0
            .lock()
            .unwrap()
            .contains(&(lost[0].project_dir.clone(), "/work/proj".to_string())),
        "the skipped run's checkout was asked to be released"
    );
    assert!(
        legs.0.lock().unwrap().contains(&bad_run),
        "the skipped run's container was asked to be released"
    );
}

/// Ruling 95: a STARTED run whose holder is proven gone is ended
/// `RecordRunnerLost`, for runner loss, and its incarnation closed.
#[tokio::test]
async fn a_run_proven_lost_after_its_runner_started_is_ended_for_runner_loss() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    let lost = lost_runs(&edge).await;
    reaper(&edge).reap(&lost).await.unwrap();
    assert_eq!(ends(&edge).await, [lost_end()]);
    assert_eq!(closed(&edge).await, [(1, "orphaned".to_string())]);
}

fn lost_end() -> (EndCause, String) {
    lost()
}

/// The race forced: two processes find the same run lost; the second's record
/// is a DUPLICATE (keyed by the run), the run ends once, its incarnation is
/// closed once, neither fails.
#[tokio::test]
async fn two_reapers_that_find_the_same_run_lost_end_it_once() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    let lost = lost_runs(&edge).await;
    reaper(&edge).reap(&lost).await.unwrap();
    reaper(&edge).reap(&lost).await.unwrap();
    assert_eq!(ends(&edge).await, [lost_end()]);
    assert_eq!(closed(&edge).await.len(), 1);
}

/// The re-read the reaper makes before it records: a run owed a runner whose
/// runner started since it was found is not orphaned, and a run that ended
/// since stays as it ended.
#[tokio::test]
async fn a_run_whose_runner_started_since_it_was_found_is_not_ended() {
    let edge = Arc::new(TestEdge::new());
    owed_run(&edge).await;
    let lost = lost_runs(&edge).await;
    as_the_runner(
        &edge,
        runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
            runtime: "fake".to_string(),
            workspace: "/work/proj".to_string(),
            pid: 7,
        }),
    )
    .await;
    assert!(reaper(&edge).reap(&lost).await.unwrap().swept.is_empty());
    assert!(ends(&edge).await.is_empty());
}

/// S18: a lost run's turn in flight is ended failed, runner-lost, BEFORE the
/// run's end (after it the run records no turn's end), so its owner is told;
/// a second reap fails it no second time.
#[tokio::test]
async fn a_lost_runs_turn_in_flight_ends_failed_before_the_run_ends() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    queued(&edge, "m-1").await;
    let lost = lost_runs(&edge).await;
    reaper(&edge).reap(&lost).await.unwrap();
    let events = run_events(&edge, SESSION).await;
    let lost_turns: Vec<Vec<String>> = events
        .iter()
        .filter_map(|event| match event {
            RunEvent::TurnConcluded(concluded)
                if matches!(concluded.outcome, runs::TurnConcludedOutcome::Lost(_)) =>
            {
                Some(concluded.message_ids.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(lost_turns, [vec!["m-1".to_string()]]);
    let at = |want: fn(&RunEvent) -> bool| events.iter().position(want).unwrap();
    assert!(
        at(|e| matches!(e, RunEvent::TurnConcluded(_)))
            < at(|e| matches!(e, RunEvent::RunEnded(_))),
        "the turn fails before the run ends"
    );
    assert!(reaper(&edge).reap(&lost).await.unwrap().swept.is_empty());
    let again = run_events(&edge, SESSION).await;
    assert_eq!(
        again
            .iter()
            .filter(|e| matches!(e, RunEvent::TurnConcluded(_)))
            .count(),
        1
    );
}

/// A started run found lost mid-turn owes the next run the messages of the turn its engine had
/// started, marked as a retry, and those of a turn it never started unmarked, each once, though a
/// second reap finds the run again.
#[tokio::test]
async fn a_run_found_lost_mid_turn_owes_the_started_turns_message_again_marked_as_a_retry() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    queued(&edge, "m-1").await;
    queued(&edge, "m-2").await;
    started_turn(&edge, "m-1").await;
    let lost = lost_runs(&edge).await;
    reaper(&edge).reap(&lost).await.unwrap();
    reaper(&edge).reap(&lost).await.unwrap();
    assert_eq!(
        requeued_marks(&edge).await,
        [("m-1".to_string(), true), ("m-2".to_string(), false)]
    );
}

/// The same when the lease's lapse ended the run: the run's end names the started turn's message
/// marked as a retry, and the follow-up that closes the incarnation hands it back so.
#[tokio::test]
async fn a_run_the_lease_ended_mid_turn_owes_the_started_turns_message_as_a_retry() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    queued(&edge, "m-1").await;
    started_turn(&edge, "m-1").await;
    let mut lost = lost_runs(&edge).await;
    edge.advance(run_ports::LEASE_SECONDS);
    run_ports::Edge::record(
        &*edge,
        runs_application::lease_lapsed_book(&runs::run_root(SESSION, 1), OTHER, None),
    )
    .await
    .unwrap();
    for run in &mut lost {
        run.ended = true;
    }
    reaper(&edge).reap(&lost).await.unwrap();
    assert_eq!(requeued_marks(&edge).await, [("m-1".to_string(), true)]);
}

/// What a lease's lapse leaves: the run is ended already (by the scheduler's
/// alarm), and what follows it is owed: the session's incarnation closed
/// `orphaned`, once.
#[tokio::test]
async fn a_run_the_lease_ended_is_followed_up_without_ending_it_again() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    let mut lost = lost_runs(&edge).await;
    runs_application::Facts::new(Arc::clone(&edge))
        .runner_lost(&runs::run_root(SESSION, 1), Vec::new())
        .await
        .unwrap();
    for run in &mut lost {
        run.ended = true;
    }
    let reaped = reaper(&edge).reap(&lost).await.unwrap().swept;
    assert_eq!(reaped.len(), 1);
    assert_eq!(ends(&edge).await.len(), 1, "no second end");
    assert_eq!(closed(&edge).await, [(1, "orphaned".to_string())]);
    reaper(&edge).reap(&lost).await.unwrap();
    assert_eq!(closed(&edge).await.len(), 1);
}

/// A message queued as a turn on a run the lease's lapse ends is lost with the run: the run's
/// end names it, and the follow-up that ends the incarnation owes it a run again (a new
/// delivery), as the run-end policy does for every other end.
#[tokio::test]
async fn a_message_queued_on_a_run_the_lease_ended_is_owed_a_run_again() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    queued(&edge, "m-1").await;
    let mut lost = lost_runs(&edge).await;
    edge.advance(run_ports::LEASE_SECONDS);
    run_ports::Edge::record(
        &*edge,
        runs_application::lease_lapsed_book(&runs::run_root(SESSION, 1), OTHER, None),
    )
    .await
    .unwrap();
    assert_eq!(ends(&edge).await.len(), 1, "the lapse ended the run");
    for run in &mut lost {
        run.ended = true;
    }
    reaper(&edge).reap(&lost).await.unwrap();
    let requeued: Vec<Vec<String>> = session_events(&edge, SESSION)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) if !ended.requeued.is_empty() => Some(
                ended
                    .requeued
                    .into_iter()
                    .map(|message| message.message_id)
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(requeued, [vec!["m-1".to_string()]]);
}

/// Ownership (P5): a run whose lease this process holds is its own, launched
/// as ever; one another holder leased is left to that holder.
#[tokio::test]
async fn a_run_whose_lease_this_process_holds_is_launched_and_another_holders_is_left() {
    let edge = Arc::new(TestEdge::new());
    let runner = ScriptedRunner::exits(0);
    let mut owner = crate::fakes::launcher(
        Arc::clone(&edge),
        runner.clone(),
        MemoryRecords::default(),
        vec![Arc::new(ScriptedEngine::answering("A", None))],
        orders_with(order("fake")),
    );
    enqueued_by(&edge, SESSION, HARP, OTHER).await;
    assert!(owner
        .step(&edge.store, edge.catalog())
        .await
        .unwrap()
        .is_empty());
    assert!(runner.seen.lock().unwrap().is_empty());

    let edge = Arc::new(TestEdge::new());
    let runner = ScriptedRunner::exits(0);
    let mut owner = crate::fakes::launcher(
        Arc::clone(&edge),
        runner.clone(),
        MemoryRecords::default(),
        vec![Arc::new(ScriptedEngine::answering("A", None))],
        orders_with(order("fake")),
    );
    enqueued(&edge, SESSION, HARP).await;
    let launched = owner.step(&edge.store, edge.catalog()).await.unwrap();
    assert_eq!(launched.len(), 1);
    assert_eq!(runner.seen.lock().unwrap().len(), 1);
    assert!(ends(&edge).await.iter().all(|end| *end != orphaned()));
}

/// A run of `session` enqueued and leased by this launcher's holder, its
/// session never minted: owed, but not yet launchable.
async fn owed_unminted(edge: &TestEdge, session: &str) {
    use angzarr_embedded::CommandBookExt as _;
    use run_ports::Edge as _;
    let enqueue: runs::RunCommand = runs::EnqueueRun {
        face: None,
        session: session.to_string(),
        incarnation: 1,
        mode: runs::RunMode::OneShot,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence {
            file_only: false,
            builtin_variables: Vec::new(),
            accepted_variables: Vec::new(),
            accepted_set: false,
        },
        fatal_findings: 0,
        fatal: Vec::new(),
        grant: None,
        untrusted_settings: Vec::new(),
        spec: None,
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    }
    .into();
    edge.handle(angzarr_embedded::v1::CommandBook::command_of(
        crate::fakes::run_cover(session),
        &enqueue,
    ))
    .await
    .unwrap();
    edge.record(runs_application::lease_taken_book(
        &runs::run_root(session, 1),
        crate::fakes::HOLDER,
        run_ports::LEASE_SECONDS,
    ))
    .await
    .unwrap();
}

/// A run is launched once ITS session's mint and loadout are recorded: another
/// run's being so, even at the same incarnation, makes nothing else ready.
#[tokio::test]
async fn a_run_is_launchable_by_its_own_record_not_by_another_runs() {
    const UNMINTED: &str = "5f0c7a52-2222-5222-8222-000000000002";
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    owed_unminted(&rig.edge, UNMINTED).await;
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert_eq!(launched.len(), 1, "only the run whose record is whole");
    assert_eq!(launched[0].session, SESSION);
    assert_eq!(
        names(&run_events(&rig.edge, UNMINTED).await),
        ["RunEnqueued"],
        "the other run is untouched"
    );
}

async fn queued(edge: &Arc<TestEdge>, message: &str) {
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(SESSION, 1)),
        edition: None,
    };
    let book = angzarr_embedded::CommandBookExt::command_of(
        cover,
        &runs::RunCommand::from(runs::QueueTurn {
            session: String::new(),
            prompt_ref: String::new(),
            resume: false,
            message_ids: vec![message.to_string()],
            delivery: runs::TurnDelivery::Wake,
            requester: None,
            retry: false,
        }),
    );
    run_ports::Edge::handle(&**edge, book).await.unwrap();
}

/// The engine of the run of `SESSION` started the turn of `message`, as its runner records it.
async fn started_turn(edge: &Arc<TestEdge>, message: &str) {
    as_the_runner(
        edge,
        runs_application::RunnerFact::TurnStarted(runs::RecordTurnStarted {
            turn: 0,
            message_ids: vec![message.to_string()],
        }),
    )
    .await;
}

/// What the session's incarnation ends owe a run again: (message, retry), in order.
async fn requeued_marks(edge: &TestEdge) -> Vec<(String, bool)> {
    session_events(edge, SESSION)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some(ended.requeued),
            _ => None,
        })
        .flatten()
        .map(|message| (message.message_id, message.retry))
        .collect()
}

/// Releases that say each run they were asked of, and answer `answer`.
struct Releasing(std::sync::Mutex<Vec<(String, String)>>, crate::Released);

impl crate::Releases for Releasing {
    fn release(&self, swept: &crate::Swept) -> crate::Released {
        self.0
            .lock()
            .unwrap()
            .push((swept.project_dir.clone(), swept.workspace.clone()));
        self.1.clone()
    }
}

/// OD-19: what a lost run held is let go through the reaper's releases, told
/// where it worked, and what that came to is in its answer.
#[tokio::test]
async fn a_lost_runs_checkout_is_released_through_the_reapers_releases() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    let lost = lost_runs(&edge).await;
    let left = crate::Released::Left {
        path: "/work/proj".to_string(),
        why: "it holds work".to_string(),
    };
    let releases = Arc::new(Releasing(std::sync::Mutex::default(), left.clone()));
    let swept = reaper(&edge)
        .releasing(Arc::clone(&releases) as Arc<dyn crate::Releases>)
        .reap(&lost)
        .await
        .unwrap()
        .swept;
    assert_eq!(swept[0].released, left);
    assert_eq!(
        *releases.0.lock().unwrap(),
        [(lost[0].project_dir.clone(), "/work/proj".to_string())]
    );
}

/// A container leg that says each run it was asked of, and answers `answer`.
struct RemovesContainers(
    std::sync::Mutex<Vec<String>>,
    isolation_ports::ContainerReleased,
);

impl isolation_ports::ContainerReleases for RemovesContainers {
    fn release(&self, run: &str) -> isolation_ports::ContainerReleased {
        self.0.lock().unwrap().push(run.to_string());
        self.1.clone()
    }
}

/// A lost run's containers are released through the container leg, asked by the run's id, and
/// its answer is reported.
#[tokio::test]
async fn a_lost_runs_containers_are_released_through_the_container_leg_by_its_run() {
    let edge = Arc::new(TestEdge::new());
    started_run(&edge).await;
    let lost = lost_runs(&edge).await;
    let legs = Arc::new(RemovesContainers(
        std::sync::Mutex::default(),
        isolation_ports::ContainerReleased::Left("busy".to_string()),
    ));
    let swept = reaper(&edge)
        .removing(Arc::clone(&legs) as Arc<dyn isolation_ports::ContainerReleases>)
        .reap(&lost)
        .await
        .unwrap()
        .swept;
    assert_eq!(
        swept[0].container,
        isolation_ports::ContainerReleased::Left("busy".to_string())
    );
    let text = uuid::Uuid::from_slice(&lost[0].run.value)
        .unwrap()
        .hyphenated()
        .to_string();
    assert_eq!(*legs.0.lock().unwrap(), [text]);
}

/// An engine that tells its command the user's home it was asked with (as
/// `FAKE_USER_HOME`), and is otherwise `0`.
struct TellsUserHome(ScriptedEngine);

impl run_ports::Engine for TellsUserHome {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(
        &self,
        request: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        self.0.prepare(request)
    }
    fn drive_turn(
        &self,
        request: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        self.0.drive_turn(request).map(|mut command| {
            if let Some(home) = &request.user_home {
                command
                    .env
                    .insert("FAKE_USER_HOME".to_string(), home.clone());
            }
            command
        })
    }
    fn finish_turn(&self, output: &run_ports::TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(
        &self,
        request: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        self.0.drive_interactive(request)
    }
}

/// The user's home the composition root resolved (USERPROFILE on Windows)
/// reaches the engine from the order as it was placed: a `session_home: host`
/// engine is given it, never the environment's HOME.
#[tokio::test]
async fn the_users_home_reaches_the_engine_as_the_order_placed_it() {
    let mut placed = order("fake");
    placed.user_home = Some(r"C:\Users\her".to_string());
    let mut rig = rig(
        TellsUserHome(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(placed),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let command = rig.runner.seen.lock().unwrap()[0].clone();
    assert_eq!(
        command.env.get("FAKE_USER_HOME").map(String::as_str),
        Some(r"C:\Users\her")
    );
}

// ------------------------------------------------------------ the workspace

/// A rig whose launcher places worktrees through `workspaces`, for one order.
fn rig_placing(order: crate::Order, workspaces: Arc<crate::fakes::ScriptedWorkspaces>) -> Rig {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order),
    );
    rig.launcher = rig.launcher.with_workspaces(workspaces);
    rig
}

/// The `RecordRunnerStarted` the launch recorded: where it said the runner works.
async fn started_in(edge: &Arc<TestEdge>) -> String {
    run_events(edge, SESSION)
        .await
        .into_iter()
        .find_map(|e| match e {
            RunEvent::RunnerStartedRecorded(s) => Some(s.workspace),
            _ => None,
        })
        .expect("a runner started")
}

/// j002200 "The same run lands in the workspace its axis dictates": the
/// engine is placed in the checkout, as every launch's setup is, in the
/// launcher's prepare: its home is prepared for it, its command runs in it,
/// and its start says so.
#[tokio::test]
async fn a_worktree_run_is_prepared_driven_and_recorded_in_its_checkout() {
    use crate::fakes::{worktree_checkout, worktree_order, ScriptedWorkspaces, WORK_DIR};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_checkout));
    let mut rig = rig_placing(worktree_order("fake", "reviewer"), Arc::clone(&workspaces));
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    let path = format!("{WORK_DIR}/reviewer");
    assert_eq!(
        rig.runner.seen.lock().unwrap()[0].cwd.as_deref(),
        Some(path.as_str())
    );
    assert_eq!(started_in(&rig.edge).await, path);
    assert_eq!(launched[0].checkout.as_ref().unwrap().path, path);
    let asked = workspaces.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].project_dir, "/work/proj");
    assert_eq!(asked[0].work_dir, WORK_DIR);
    assert_eq!(asked[0].agent, "reviewer");
}

/// A worktree is never replaced by the live project: outside git the launch
/// fails with the coded refusal and nothing starts.
#[tokio::test]
async fn a_worktree_that_cannot_be_had_fails_the_launch_and_never_runs_in_the_project() {
    use crate::fakes::{worktree_order, worktree_unavailable, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_unavailable));
    let mut rig = rig_placing(worktree_order("fake", "reviewer"), workspaces);
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::NotStarted { detail } if detail.contains(isolation_ports::WorktreeUnavailable { project: String::new(), why: String::new() }.code())),
        "{:?}",
        launched[0].outcome
    );
    assert_eq!(launched[0].checkout, None);
    assert!(
        rig.runner.seen.lock().unwrap().is_empty(),
        "nothing spawned"
    );
}

/// The end a launch that prepared nothing records carries the cause as its
/// code and args, not only as the English `detail` of the same end.
#[tokio::test]
async fn a_launch_that_prepares_nothing_records_the_cause_as_a_code_and_args() {
    use crate::fakes::{worktree_order, worktree_unavailable, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_unavailable));
    let mut rig = rig_placing(worktree_order("fake", "reviewer"), workspaces);
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let cause = isolation_ports::WorktreeUnavailable {
        project: String::new(),
        why: String::new(),
    };
    let ended = run_events(&rig.edge, SESSION)
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("the run ended");
    assert_eq!(ended.code, cause.code());
    let args: Vec<(&str, &str)> = ended
        .args
        .iter()
        .map(|a| (a.name.as_str(), a.text.as_str()))
        .collect();
    assert!(
        args.contains(&("why", "it is not a git repository")),
        "{args:?}"
    );
}

/// A worktree the port refuses (an occupant it will not adopt, a git that
/// hung) starts nothing: the launch fails, deterministically.
#[tokio::test]
async fn a_refused_worktree_ends_the_run_as_a_failed_launch() {
    use crate::fakes::{worktree_order, worktree_refused, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_refused));
    let mut rig = rig_placing(worktree_order("fake", "reviewer"), workspaces);
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::NotStarted { detail } if detail.contains("run-ports-records-bad-path")),
        "{:?}",
        launched[0].outcome
    );
    assert!(
        rig.runner.seen.lock().unwrap().is_empty(),
        "nothing spawned"
    );
    let events = run_events(&rig.edge, SESSION).await;
    assert!(events.iter().any(|e| matches!(e,
        RunEvent::RunEnded(ended) if ended.cause == EndCause::LaunchFailed)));
}

/// A launcher with no workspaces port refuses a worktree run; it is never
/// placed in the project.
#[tokio::test]
async fn a_worktree_run_with_no_workspaces_port_is_refused() {
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(crate::fakes::worktree_order("fake", "reviewer")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    let refusal = crate::LaunchError::NoWorkspaces {
        project: String::new(),
    };
    assert!(
        matches!(&launched[0].outcome, Outcome::NotStarted { detail } if detail.contains(refusal.code())),
        "{:?}",
        launched[0].outcome
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

/// The live project asks the port nothing.
#[tokio::test]
async fn a_run_in_the_project_asks_no_workspace() {
    use crate::fakes::{worktree_checkout, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_checkout));
    let mut rig = rig_placing(order("fake"), Arc::clone(&workspaces));
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(workspaces.asked.lock().unwrap().is_empty());
    assert_eq!(launched[0].checkout, None);
    assert_eq!(started_in(&rig.edge).await, "/work/proj");
}

/// Owner ruling 2026-11-12 (Q2): a checkout is let go once its engine is over:
/// removed when clean, through the workspaces port, which removes it
/// WIP-safely and says what it left.
#[tokio::test]
async fn a_checkout_is_released_through_the_workspaces_port() {
    use crate::fakes::{worktree_checkout, worktree_order, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_checkout).leaving("it has work"));
    let mut rig = rig_placing(worktree_order("fake", "reviewer"), Arc::clone(&workspaces));
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    let checkout = launched[0].checkout.clone().unwrap();
    assert!(
        workspaces.removed.lock().unwrap().is_empty(),
        "not at launch"
    );
    assert_eq!(
        rig.launcher.release(&checkout, &[]),
        isolation_ports::Removal::Left("it has work".to_string())
    );
    assert_eq!(
        *workspaces.removed.lock().unwrap(),
        [(checkout.repo_dir.clone(), checkout.path.clone())]
    );
}

/// A launcher that makes no worktrees removes none.
#[tokio::test]
async fn a_launcher_with_no_workspaces_leaves_a_checkout() {
    let rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    let checkout = isolation_ports::Checkout {
        path: "/h/w/reviewer".to_string(),
        branch: "ctxloom/h/reviewer".to_string(),
        repo_dir: "/work/proj".to_string(),
        reused: false,
    };
    assert!(matches!(
        rig.launcher.release(&checkout, &[]),
        isolation_ports::Removal::Left(_)
    ));
}

/// A placed engine works outside the project: the launch names the live
/// project to it, and so to its hook processes and the agent's own `ctxloom`
/// calls, as CTXLOOM_ROOT, over any the caller had, and no entry replaces it.
#[tokio::test]
async fn the_engine_is_told_the_live_project_whatever_its_workspace() {
    use crate::fakes::{worktree_checkout, worktree_order, ScriptedWorkspaces};
    let mut order = worktree_order("fake", "reviewer");
    order.env.insert(
        run_ports::ROOT_VARIABLE.to_string(),
        "/elsewhere".to_string(),
    );
    order.settings.env = vec![env_template::Entry {
        variable: run_ports::ROOT_VARIABLE.to_string(),
        template: env_template::Template::parse("/permitted").unwrap(),
    }];
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_checkout));
    let mut rig = rig_placing(order, workspaces);
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let seen = rig.runner.seen.lock().unwrap();
    assert_eq!(
        seen[0]
            .env
            .get(run_ports::ROOT_VARIABLE)
            .map(String::as_str),
        Some("/work/proj")
    );
    assert_ne!(seen[0].cwd.as_deref(), Some("/work/proj"), "placed");
}

/// An order with no project names none.
#[tokio::test]
async fn an_order_with_no_project_names_no_root() {
    let mut order = order("fake");
    order.cwd = None;
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert!(!rig.runner.seen.lock().unwrap()[0]
        .env
        .contains_key(run_ports::ROOT_VARIABLE));
}

/// The trust entry (plan §6): an engine that keys its state by the directory
/// it runs in (claude's `.claude.json`, `projects.<cwd>.hasTrustDialogAccepted`,
/// which `seeded_state` writes from `PrepareRequest.cwd`) is prepared with the
/// checkout's path as the workspaces port gave it, which `GitWorkspaces`
/// resolves (macOS's `/private/var`), so the checkout is the directory
/// trusted, not the project.
#[tokio::test]
async fn the_engines_state_is_keyed_by_the_checkout_it_is_placed_in() {
    use crate::fakes::{worktree_checkout, worktree_order, Merging, ScriptedWorkspaces, WORK_DIR};
    let mut rig = rig(
        Merging(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(worktree_order("fake", "reviewer")),
    );
    rig.launcher = rig
        .launcher
        .with_workspaces(Arc::new(ScriptedWorkspaces::new(worktree_checkout)));
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    assert_eq!(
        rig.records.text(HARP, "home/state.json"),
        Some(format!("+{WORK_DIR}/reviewer"))
    );
}

/// Owner ruling 2026-11-12: what the run's selection carries rides its launch,
/// handed to the engine's prepare whatever its workspace.
#[tokio::test]
async fn the_engine_is_prepared_with_the_launchs_surfaces() {
    let engine = ScriptedEngine::answering("A", None);
    let prepared = Arc::clone(&engine.prepared);
    let mut order = order("fake");
    order.surfaces = run_ports::LaunchSurfaces(surface_ports::Inputs {
        deny_tools: vec!["Bash".to_string()],
        statusline: true,
        ..Default::default()
    });
    let mut rig = rig(engine, ScriptedRunner::exits(0), orders_with(order.clone()));
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let prepared = prepared.lock().unwrap();
    assert_eq!(prepared.len(), 1);
    assert_eq!(prepared[0].surfaces, order.surfaces);
}

/// Owner ruling 2026-11-12 (Q3): what a launch carries that its engine reads
/// only from where it works is written into the session's checkout, hidden
/// from git there, and taken out at its release, before the checkout goes.
#[tokio::test]
async fn files_the_engine_reads_where_it_works_go_into_its_checkout_and_out_at_release() {
    use crate::fakes::{
        worktree_checkout, worktree_order, Placing, ScriptedWorkspaces, PLACED, PLACED_SCRIPT,
        WORK_DIR,
    };
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_checkout));
    let mut rig = rig(
        Placing(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(worktree_order("fake", "reviewer")),
    );
    rig.launcher = rig.launcher.with_workspaces(Arc::clone(&workspaces) as _);
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    let path = format!("{WORK_DIR}/reviewer");
    assert_eq!(
        workspaces.asked.lock().unwrap()[0].artifact_patterns,
        [".placed/"]
    );
    assert_eq!(
        *workspaces.files.lock().unwrap(),
        [
            format!("{path}/{PLACED}"),
            format!("{path}/{PLACED_SCRIPT} (executable)")
        ]
    );
    assert_eq!(launched[0].checkout_files, [PLACED, PLACED_SCRIPT]);
    let checkout = launched[0].checkout.clone().unwrap();
    rig.launcher.release(&checkout, &launched[0].checkout_files);
    assert_eq!(
        *workspaces.files.lock().unwrap(),
        [
            format!("{path}/{PLACED}"),
            format!("{path}/{PLACED_SCRIPT} (executable)"),
            format!("-{path}/{PLACED}"),
            format!("-{path}/{PLACED_SCRIPT}"),
            format!("remove {path}")
        ]
    );
}

/// A file the engine says is executable (a skill's declared script, step 3)
/// is written executable in its home; every other one is not.
#[tokio::test]
async fn a_home_file_the_engine_says_is_executable_is_written_executable() {
    use crate::fakes::{Placing, PLACED_SCRIPT};
    let mut rig = rig(
        Placing(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    rig.step().await;
    let script = format!("home/{PLACED_SCRIPT}");
    assert_eq!(
        rig.records.text(HARP, &script).as_deref(),
        Some("#!/bin/sh\n")
    );
    assert!(rig.records.is_executable(HARP, &script));
    assert!(!rig.records.is_executable(HARP, "home/ctx.md"));
}

/// In the live project nothing of it is written: the project is not the
/// launch's to write.
#[tokio::test]
async fn files_the_engine_reads_where_it_works_never_go_into_the_live_project() {
    use crate::fakes::{worktree_order, worktree_unavailable, Placing, ScriptedWorkspaces};
    let workspaces = Arc::new(ScriptedWorkspaces::new(worktree_unavailable));
    let mut rig = rig(
        Placing(ScriptedEngine::answering("A", None)),
        ScriptedRunner::exits(0),
        orders_with(worktree_order("fake", "reviewer")),
    );
    rig.launcher = rig.launcher.with_workspaces(Arc::clone(&workspaces) as _);
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(workspaces.files.lock().unwrap().is_empty());
    assert!(launched[0].checkout_files.is_empty());
}

/// Owner, 2026-11-12 (Windows): std's spawn searches PATH for `<name>.exe`
/// alone, so the launch finds the program itself, on the command's own PATH,
/// and spawns the file found: a child's turn and the terminal's alike.
#[tokio::test]
async fn the_program_found_is_the_file_spawned_for_a_turn_and_for_the_terminal() {
    for interactive in [false, true] {
        let mut ordered = order("fake");
        ordered.interactive = interactive;
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0).finding(Ok(r"C:\npm\claude.cmd".to_string())),
            orders_with(ordered),
        );
        enqueued(&rig.edge, SESSION, HARP).await;
        rig.step().await;
        let seen = if interactive {
            rig.runner.seen_terminal.lock().unwrap().clone()
        } else {
            rig.runner.seen.lock().unwrap().clone()
        };
        assert_eq!(seen.len(), 1, "interactive {interactive}");
        assert_eq!(seen[0].program, r"C:\npm\claude.cmd");
    }
}

/// A program found on no directory of the PATH is not started, in the words
/// that say what was looked for and where; nothing is spawned.
#[tokio::test]
async fn a_program_found_nowhere_is_not_started_naming_what_was_searched() {
    let missing = run_ports::ProgramNotFound {
        program: "claude".to_string(),
        names: vec!["claude.exe".to_string(), "claude.cmd".to_string()],
        dirs: vec![r"C:\bin".to_string()],
    };
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0).finding(Err(missing)),
        orders_with(order("fake")),
    );
    enqueued(&rig.edge, SESSION, HARP).await;
    let launched = rig.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::ProgramNotFound(missing)
            if missing.names == ["claude.exe", "claude.cmd"] && missing.dirs == [r"C:\bin"]),
        "{launched:?}"
    );
    assert_eq!(
        names(&run_events(&rig.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

/// std refuses a batch file an argument of more than one line ("batch file
/// arguments are invalid"): on Windows the terminal's multi-line opening
/// prompt to a `claude.cmd` is refused, typed, before the spawn. One line, an
/// executable, or another OS is spawned.
#[tokio::test]
async fn a_batch_files_multi_line_prompt_is_refused_before_the_spawn_on_windows() {
    let launch = |os: &str, prompt: &str, found: &str| {
        let mut interactive = order("fake");
        interactive.interactive = true;
        interactive.prompt = prompt.to_string();
        let mut rig = rig(
            ScriptedEngine::answering("A", None),
            ScriptedRunner::exits(0).finding(Ok(found.to_string())),
            orders_with(interactive),
        );
        rig.launcher = rig.launcher.on_os(os);
        rig
    };
    let mut refused = launch("windows", "one\ntwo", r"C:\npm\claude.cmd");
    enqueued(&refused.edge, SESSION, HARP).await;
    let launched = refused.step().await;
    assert!(
        matches!(&launched[0].outcome, Outcome::BatchArguments(refusal)
            if refusal.program == r"C:\npm\claude.cmd"),
        "{launched:?}"
    );
    assert!(refused.runner.seen_terminal.lock().unwrap().is_empty());
    assert_eq!(
        names(&run_events(&refused.edge, SESSION).await),
        ["RunEnqueued", "RunEnded"]
    );

    for (os, prompt, found) in [
        ("windows", "one line", r"C:\npm\claude.cmd"),
        ("windows", "one\ntwo", r"C:\bin\claude.exe"),
        ("linux", "one\ntwo", "/bin/claude.cmd"),
    ] {
        let mut spawned = launch(os, prompt, found);
        enqueued(&spawned.edge, SESSION, HARP).await;
        let launched = spawned.step().await;
        assert!(
            matches!(launched[0].outcome, Outcome::Ended { .. }),
            "{os} {found}: {launched:?}"
        );
    }
}

/// Ruling 168's seam at the launch: the launcher asks the engine of the name,
/// and an engine it cannot drive says nothing.
#[test]
fn the_launcher_asks_the_named_engine_for_its_advice() {
    let engine = ScriptedEngine {
        advises: true,
        ..ScriptedEngine::answering("A", None)
    };
    let advised = Arc::clone(&engine.advised);
    let rig = rig(engine, ScriptedRunner::exits(0), orders_with(order("fake")));
    let planned = run_ports::Planned {
        os: "windows".to_string(),
        interactive: true,
        ..run_ports::Planned::default()
    };
    assert_eq!(rig.launcher.advise("fake", &planned).len(), 1);
    assert_eq!(*advised.lock().unwrap(), vec![planned.clone()]);
    assert!(rig.launcher.advise("other", &planned).is_empty());

    let quiet = rig_quiet();
    assert!(quiet.launcher.advise("fake", &planned).is_empty());
}

fn rig_quiet() -> Rig {
    rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    )
}

/// Owner, 2026-11-19 evening: a turn is waited on by PARKING a thread, and
/// never a runtime worker (`finish` blocks). Forced, no sleep: a runtime of ONE
/// worker, a turn whose command is held at a point the test releases, and an
/// unrelated task that must run meanwhile. With the wait on the worker it
/// never does (the bound only turns that hang into a failure).
#[test]
fn a_parked_turn_does_not_take_the_only_worker() {
    parked_turn_leaves_the_worker(false);
}

/// The terminal session is waited on the same way.
#[test]
fn a_parked_terminal_session_does_not_take_the_only_worker() {
    parked_turn_leaves_the_worker(true);
}

fn parked_turn_leaves_the_worker(interactive: bool) {
    let mut order = order("fake");
    order.interactive = interactive;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let mut rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order),
    );
    rig.launcher = rig.launcher.with_parks(Arc::new(BlockingPool));
    let (parked, hear_parked) = std::sync::mpsc::channel::<()>();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (parked, held) = (Mutex::new(parked), Mutex::new(held));
    *rig.runner.during.lock().unwrap() = Some(Arc::new(move || {
        parked.lock().unwrap().send(()).unwrap();
        held.lock().unwrap().recv().unwrap();
    }));
    let edge = Arc::clone(&rig.edge);
    let turn = runtime.spawn(async move {
        enqueued(&edge, SESSION, HARP).await;
        rig.step().await
    });
    hear_parked.recv().unwrap();
    let (done, hear_done) = std::sync::mpsc::channel::<()>();
    runtime.spawn(async move {
        let _ = done.send(());
    });
    let ran = hear_done.recv_timeout(std::time::Duration::from_secs(30));
    release.send(()).unwrap();
    assert!(
        ran.is_ok(),
        "an unrelated task ran while the turn was parked"
    );
    assert_eq!(runtime.block_on(turn).unwrap().len(), 1);
}

/// The composition root's parking, as a runtime with a blocking pool gives it.
struct BlockingPool;

impl run_ports::Parks for BlockingPool {
    fn park(
        &self,
        running: Box<dyn run_ports::Running>,
    ) -> run_ports::BoxFuture<'static, Result<run_ports::TurnOutput, LaunchFailure>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || running.finish())
                .await
                .expect("the parked thread did not panic")
        })
    }
}

/// `parks_turns` says what `with_parks` set, and a new launcher parks nothing.
#[test]
fn a_launcher_parks_its_turns_only_once_told_to() {
    let rig = rig(
        ScriptedEngine::answering("A", None),
        ScriptedRunner::exits(0),
        orders_with(order("fake")),
    );
    assert!(!rig.launcher.parks_turns());
    assert!(rig
        .launcher
        .with_parks(Arc::new(BlockingPool))
        .parks_turns());
}
