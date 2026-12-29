//! What ends a one-off request before its agent does, each guard alone, so that one taken out fails at once.

use run::domain::{RunEvent, TurnEnded};
use words::domain::TurnEnd;

use super::{reason_to_stop, Taking};

fn turn(how: TurnEnd) -> RunEvent {
    TurnEnded {
        messages: vec!["m1".into()],
        how,
        text: "the tests pass".into(),
        turn: 0,
        pieces: 0,
        goes_on: false,
    }
    .into()
}

fn nobody_declined() -> tokio::sync::watch::Receiver<Option<String>> {
    tokio::sync::watch::channel(None).1
}

#[test]
fn nothing_ends_a_request_whose_turn_has_not_ended_and_whose_asks_stand() {
    assert_eq!(reason_to_stop(&[], &nobody_declined()), None);
}

#[test]
fn the_end_of_the_first_turn_ends_it_with_no_unanswered_ask() {
    for how in [TurnEnd::Answered, TurnEnd::Failed] {
        assert_eq!(
            reason_to_stop(&[turn(how)], &nobody_declined()),
            Some(None),
            "{how:?}"
        );
    }
}

#[test]
fn a_declined_ask_ends_it_and_names_the_call() {
    let (tx, rx) = tokio::sync::watch::channel(None);
    tx.send(Some("call-1".to_owned())).unwrap();
    assert_eq!(reason_to_stop(&[], &rx), Some(Some("call-1".to_owned())));
}

#[test]
fn a_declined_ask_comes_before_the_end_of_a_turn_that_followed_it() {
    // The agent is told that nobody answered, and its turn may end after that: the request ended at the ask.
    let (tx, rx) = tokio::sync::watch::channel(None);
    tx.send(Some("call-1".to_owned())).unwrap();
    assert_eq!(
        reason_to_stop(&[turn(TurnEnd::Answered)], &rx),
        Some(Some("call-1".to_owned()))
    );
}

/// The usage limit is the body's to end, with its time: the request stops nothing at it, whichever comes first.
#[test]
fn a_turn_that_ended_at_the_usage_limit_does_not_end_the_request_by_a_stop_of_its_own() {
    assert_eq!(
        reason_to_stop(&[turn(TurnEnd::Limit)], &nobody_declined()),
        None
    );
}

fn given_before(ids: &[&str]) -> Taking {
    Taking {
        texts: ids
            .iter()
            .map(|id| words::domain::Text {
                id: (*id).to_owned(),
                text: format!("words of {id}"),
                way: words::domain::Way::Wake,
                from: "alice".to_owned(),
                retry: false,
            })
            .collect(),
        taken: Vec::new(),
        answered: Vec::new(),
    }
}

fn settled(
    held: &[&str],
    lacking: &[&str],
    turn: worker_runner::TurnAfter,
) -> worker_runner::Settled {
    let ids = |l: &[&str]| {
        l.iter()
            .map(|m| worker_ports::MessageId::from(*m))
            .collect()
    };
    worker_runner::Settled {
        held: ids(held),
        lacking: ids(lacking),
        turn,
        answer: None,
    }
}

/// RUN-FEED-002 after a stop: what the conversation lacks is given; what it holds and the stop cut is done, and the agent is not
/// told to go on with that turn. After a crash the same held message is gone on with.
#[test]
fn a_held_message_that_a_stop_cut_is_done_and_one_that_a_crash_lost_is_gone_on_with() {
    let cut = ["m1".to_owned()];
    let mut stop = given_before(&["m1", "m2"]);
    stop.settle_with(
        settled(&["m1"], &["m2"], worker_runner::TurnAfter::GoesOn),
        &cut,
    );
    assert!(
        stop.taken.is_empty(),
        "no turn is gone on with: {:?}",
        stop.taken
    );
    assert_eq!(stop.answered.len(), 1);
    assert_eq!(stop.answered[0].messages, ["m1"]);
    assert_eq!(
        stop.answered[0].text, "[this turn was cut, and has no answer]",
        "said as it was: cut by the stop"
    );

    let mut crash = given_before(&["m1"]);
    crash.settle_with(settled(&["m1"], &[], worker_runner::TurnAfter::GoesOn), &[]);
    assert_eq!(crash.taken, ["m1"]);
    assert!(crash.answered.is_empty());
}

// ---- the guidance that hooks gave, read from the runs before (review of 28 December, finding 4) ----

fn started_in(conversation: &str) -> RunEvent {
    run::domain::AgentStarted {
        conversation: conversation.to_owned(),
        pid: 1,
        process_started: String::new(),
    }
    .into()
}

fn gave(held: &[&str]) -> RunEvent {
    run::domain::GuidanceGiven {
        held: held.iter().map(|h| (*h).to_owned()).collect(),
    }
    .into()
}

/// The last record of the run that held the conversation is what it holds; a run of another conversation says nothing of it.
#[test]
fn the_last_record_of_the_run_that_held_the_conversation_is_what_hooks_gave() {
    use super::{guidance_step, GuidanceStep};
    assert_eq!(
        guidance_step(&[started_in("c1"), gave(&["a"]), gave(&["a", "b"])], "c1"),
        GuidanceStep::Held(vec!["a".into(), "b".into()])
    );
    assert_eq!(
        guidance_step(&[started_in("c2"), gave(&["a"])], "c1"),
        GuidanceStep::NotOfIt
    );
}

/// A run that recorded nothing held what the conversation it began from held; one that began a conversation of its own, nothing.
#[test]
fn a_run_that_recorded_nothing_leads_back_to_the_conversation_it_began_from() {
    use super::{guidance_step, GuidanceStep};
    let begun_from = |from: &str| -> RunEvent {
        run::domain::RunBegun {
            resume: from.to_owned(),
            ..Default::default()
        }
        .into()
    };
    assert_eq!(
        guidance_step(&[begun_from("c0"), started_in("c1")], "c1"),
        GuidanceStep::From("c0".into())
    );
    assert_eq!(
        guidance_step(&[begun_from(""), started_in("c1")], "c1"),
        GuidanceStep::Nothing
    );
}

/// What the process looks behind on at a start is each component of its own but the asker, whose waiting call is dead with its process.
#[test]
fn the_runner_looks_behind_on_every_component_of_its_own_but_the_asker() {
    let mut named: Vec<&str> = super::components().collect();
    named.sort_unstable();
    assert_eq!(
        named,
        [
            "policy-to-worker",
            "reactor-clearer",
            "reactor-feeder",
            "reactor-starter",
            "reactor-stopper"
        ]
    );
}

/// Review of 28 December (second round), finding 12: a run is ordered to resume a conversation whose file was never written. `begin`
/// then starts a new one, with the role's guidance in its program's prompt; the hooks must not give the same guidance a second time.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a role and its guidance to its own directory"
)]
fn a_conversation_that_was_never_written_is_not_given_its_guidance_twice() {
    use std::sync::Arc;
    let dir = test_dir::TestDir::new("life-guidance");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    // The role is an entry of the project's `agents:`, its guidance one fragment of a bundle that its profile names.
    let put = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let own = "project/.ctxloom/content/bundles/v2/project";
    put(
        "project/.ctxloom/config.yaml",
        "schema_version: 10\nagents:\n  dev:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    put(
        &format!("{own}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &format!("{own}/profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&format!("{own}/fragments/rules.md"), "always say hello\n");
    let places = worker_host::Places::at(&data).expect("places");
    let fs: Arc<dyn file_system::Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = process_env::EnvSnapshot::of([
        ("PATH", "/usr/bin:/bin"),
        ("HOME", dir.path().join("account").to_str().unwrap()),
    ]);
    let seams = crate::seams::Seams::real();
    let host = super::Host {
        env: &env,
        fs,
        places: &places,
        seams: &seams,
        agent_env: std::collections::BTreeMap::new(),
    };
    let args = super::Args {
        worker: worker_ports::WorkerName::from("brisk-copper-moth"),
        run: worker_ports::RunId::from("brisk-copper-moth.2"),
        at: worker_ports::WorkerAt::Pipes,
        one_off: false,
    };
    let order = runner_wire::wire::Order {
        resume: "no-such-conversation".into(),
        loadout: Some(words::wire::Loadout {
            role: "dev".into(),
            folder: "/work".into(),
            library_folder: dir.path().join("project").display().to_string(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let guidance = runtime.block_on(super::guidance_of(
        &host,
        &args,
        &order,
        &Default::default(),
    ));
    let (text, _) = guidance.due(false);
    assert_eq!(
        text, None,
        "the new conversation holds the guidance in its prompt already"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a library to its own directory"
)]
fn a_block_given_again_after_an_edit_keeps_the_name_the_agent_was_given_also_when_a_twin_has_come()
{
    use std::sync::Arc;

    use test_dir::TestDir;

    let dir = TestDir::new("life-guidance-names");
    let put = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let own = "project/.ctxloom/content/bundles/v2/project";
    put(
        "project/.ctxloom/config.yaml",
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    put(
        &format!("{own}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &format!("{own}/profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&format!("{own}/fragments/tone.md"), "TONE-BODY\n");
    let fs: Arc<dyn file_system::Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap());
    let flavor = process_env::EnvSnapshot::of([("X", "y")]).flavor();
    let env = process_env::EnvSnapshot::from_parts(
        flavor,
        Ok(dir.path().to_path_buf()),
        dir.path().join("tmp"),
        [("HOME".into(), dir.path().join("account").into_os_string())],
    );
    let config = crate::real::FileConfig::new(Arc::clone(&fs), dir.path().join("data"))
        .with_libraries(crate::real::libraries_of(&fs, &env, ""));
    let folder = dir.path().join("project");
    // The agent was started with the one fragment, given the short name; the twin and the correction come while it runs.
    let names = [(
        "ctxloom+local:project#fragments/tone".to_owned(),
        "project#tone".to_owned(),
    )]
    .into();
    let launched = vec!["<fragment name=\"project#tone\">\nTONE-BODY\n</fragment>".to_owned()];
    let guidance =
        super::Guidance::new(config, "scribe", folder.to_str().unwrap(), names, launched);
    put(
        &format!("{own}/profiles/writing.yaml"),
        "bundles: [project, team/project]\n",
    );
    put(
        "project/.ctxloom/content/bundles/v2/team/project/bundle.yaml",
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        "project/.ctxloom/content/bundles/v2/team/project/fragments/tone.md",
        "TWIN-BODY\n",
    );
    put(&format!("{own}/fragments/tone.md"), "TONE-CORRECTED\n");
    let (text, _) = guidance.due(false);
    let text = text.expect("something is due");
    assert!(
        text.contains("<fragment name=\"project#tone\">\nTONE-CORRECTED\n</fragment>"),
        "the correction has the name it had: {text}"
    );
    assert!(
        text.contains("<fragment name=\"ctxloom+local:team/project#fragments/tone\">\nTWIN-BODY"),
        "the twin takes its full reference: {text}"
    );
}

#[test]
fn the_names_an_agent_was_given_are_found_again_from_the_opening_by_short_name_or_full_reference() {
    let item = |reference: &str| loadout::Block {
        name: String::new(),
        reference: reference.to_owned(),
        block: String::new(),
    };
    let fresh = [
        item("ctxloom+local:project#fragments/tone"),
        item("ctxloom+local:team/project#fragments/tone"),
        item("ctxloom+local:testing#fragments/tdd"),
        item(""),
    ];
    // The first two were given by their full references, the third by its short name (the twin had come before the start).
    let given = vec![
        "ctxloom+local:project#fragments/tone".to_owned(),
        "ctxloom+local:team/project#fragments/tone".to_owned(),
        "testing#tdd".to_owned(),
    ];
    let names = super::names_given(&fresh, &given);
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(names["ctxloom+local:testing#fragments/tdd"], "testing#tdd");
    assert_eq!(
        names["ctxloom+local:project#fragments/tone"],
        "ctxloom+local:project#fragments/tone"
    );
    assert!(
        super::names_given(&fresh, &[]).is_empty(),
        "a worker opened before names were recorded"
    );
}

/// An earlier run whose report the daemon failed on (a dead letter is left) is not marked as reported: the next run opens its store
/// again, which is what a corrected daemon is waiting for.
#[test]
fn a_store_that_still_has_something_to_tell_is_not_marked_and_one_that_has_nothing_is() {
    let marked = std::cell::Cell::new(0);
    let write = || {
        marked.set(marked.get() + 1);
        Ok(())
    };
    assert!(!super::mark_when(false, write).expect("no failure"));
    assert_eq!(marked.get(), 0, "a dead letter is left: nothing is written");
    assert!(super::mark_when(true, write).expect("no failure"));
    assert_eq!(marked.get(), 1);
}

// ---- the daemon is asked again when the files changed under its judgement ----

/// A daemon that answers each ask with the next order of its script, and counts the asks. Nothing else is asked of it here.
struct Scripted {
    asked: std::sync::atomic::AtomicUsize,
}

impl runner_wire::RunnerAsks for Scripted {
    fn what_to_start(
        &self,
        _: runner_wire::wire::WhatToStart,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::ToStart, runner_wire::AskError>> {
        let n = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            Ok(runner_wire::ToStart::Order(runner_wire::wire::Order {
                // The order's own text says which ask made it.
                resume: format!("ask-{n}"),
                ..runner_wire::wire::Order::default()
            }))
        })
    }
    fn open_child(
        &self,
        _: String,
        _: runner_wire::wire::OpenChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildOpened, runner_wire::AskError>>
    {
        unimplemented!()
    }
    fn send_message(
        &self,
        _: String,
        _: runner_wire::wire::SendMessage,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Sent, runner_wire::AskError>>
    {
        unimplemented!()
    }
    fn stop_child(
        &self,
        _: String,
        _: runner_wire::wire::StopChild,
    ) -> futures::future::BoxFuture<
        '_,
        Result<runner_wire::wire::ChildStopped, runner_wire::AskError>,
    > {
        unimplemented!()
    }
    fn clear_child(
        &self,
        _: String,
        _: runner_wire::wire::ClearChild,
    ) -> futures::future::BoxFuture<
        '_,
        Result<runner_wire::wire::ChildCleared, runner_wire::AskError>,
    > {
        unimplemented!()
    }
    fn close_child(
        &self,
        _: String,
        _: runner_wire::wire::CloseChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildClosed, runner_wire::AskError>>
    {
        unimplemented!()
    }
    fn list_workers(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Workers, runner_wire::AskError>>
    {
        unimplemented!()
    }
}

async fn judged_with(differences: impl Fn(usize) -> Option<Vec<String>>) -> (super::Asked, usize) {
    let asks = Scripted { asked: 0.into() };
    let (_notices, _feed) = super::super::notices::Notices::fed();
    let mut hearing = _notices.listener();
    let run = worker_ports::RunId::from("w.1");
    let asked = super::ask_judged(&asks, &mut hearing, &run, &|order| {
        let n: usize = order.resume.trim_start_matches("ask-").parse().unwrap();
        differences(n)
    })
    .await
    .expect("an answer");
    let times = asks.asked.load(std::sync::atomic::Ordering::SeqCst);
    (asked, times)
}

#[tokio::test]
async fn an_order_that_the_files_agree_with_is_launched_at_the_first_ask() {
    let (asked, times) = judged_with(|_| None).await;
    assert!(matches!(asked, super::Asked::Order(_)));
    assert_eq!(times, 1);
}

#[tokio::test]
async fn files_that_changed_under_the_judgement_launch_nothing_and_the_daemon_is_asked_anew() {
    // The files differ from the first judgement, and agree with the second.
    let (asked, times) =
        judged_with(|n| (n == 0).then(|| vec!["hook x has changed".to_owned()])).await;
    let super::Asked::Order(order) = asked else {
        panic!("not launched on the new judgement");
    };
    assert_eq!(
        order.resume, "ask-1",
        "the order of the second ask is the one that is launched"
    );
    assert_eq!(times, 2);
}

#[tokio::test]
async fn files_that_keep_changing_are_asked_anew_a_few_times_and_then_said_and_not_launched() {
    let (asked, times) = judged_with(|_| Some(vec!["hook x is gone".to_owned()])).await;
    let super::Asked::Changed(changes) = asked else {
        panic!("launched on a difference");
    };
    assert_eq!(changes, ["hook x is gone"]);
    assert_eq!(times, 1 + super::JUDGED_AGAIN);
}
