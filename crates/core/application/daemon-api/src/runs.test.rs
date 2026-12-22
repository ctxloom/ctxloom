//! `CreateRun`, `GetRun` and `WatchRun` (U4, T7) over the daemon's
//! one-shots, their host scripted: what the daemon is asked to host, and
//! how a placed and an ended run are answered and watched.

use std::sync::{Arc, Mutex};

use daemon_application::{HostRequest, OneShotHost, OneShots, Told};
use daemon_proto::v1;
use run_application::{Done, Placement, RunError};
use run_control::Answer;
use run_ports::Edge as _;

use crate::server::tests::{fixture, refused};
use crate::ApiError;

const ROOT: &str = "0195f0a4-7b1e-7000-8000-000000000001";
const SESSION: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";

/// A host that answers each one-shot at once, as scripted, keeping what it
/// was asked.
struct Scripted {
    refuse: bool,
    asked: Arc<Mutex<Vec<HostRequest>>>,
}

impl OneShotHost for Scripted {
    fn host(&self, request: HostRequest, told: Told) -> Option<std::thread::JoinHandle<()>> {
        self.asked.lock().unwrap().push(request);
        if self.refuse {
            told.done(Done {
                result: Err(RunError::Refused(runs::RunRejection::NoPrompt)),
                notices: vec![library_application::Notice::AgentNotDefinedYet {
                    agent: "before".to_string(),
                }],
            });
        } else {
            told.placed(&Placement {
                run: ROOT.to_string(),
                session: "s".to_string(),
                name: SESSION.to_string(),
                harp: "amber-quiet-heron".to_string(),
                engine: "claude-code".to_string(),
                ..Default::default()
            });
            told.done(Done {
                result: Ok(Answer {
                    harp: "amber-quiet-heron".to_string(),
                    session: "s".to_string(),
                    engine: "claude-code".to_string(),
                    answer: "HELLO".to_string(),
                }),
                notices: Vec::new(),
            });
        }
        None
    }
}

fn one_shots(refuse: bool) -> (Arc<OneShots>, Arc<Mutex<Vec<HostRequest>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let hosted = Arc::new(OneShots::new(Box::new(Scripted {
        refuse,
        asked: Arc::clone(&asked),
    })));
    (hosted, asked)
}

fn one_shot(parent: &str) -> v1::CreateRunRequest {
    v1::CreateRunRequest {
        parent: parent.to_string(),
        mode: v1::run::Mode::OneShot as i32,
        prompt: "hi".to_string(),
        agent: "dev".to_string(),
        caller: Some(v1::Caller {
            cwd: "/work/sub".to_string(),
            env: Some(v1::EnvVars {
                vars: vec![v1::EnvVar {
                    name: "PATH".to_string(),
                    value: "/bin".to_string(),
                }],
            }),
            ..v1::Caller::default()
        }),
        ..v1::CreateRunRequest::default()
    }
}

/// A one-shot CreateRun in a registered project is hosted with that project, the caller's directory and environment and the prompt, and answers the run once the host has placed it.
#[tokio::test]
async fn a_one_shot_is_hosted_in_its_project_and_answered_once_placed() {
    let f = fixture();
    f.api
        .resolve_project(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work".to_string(),
                ..v1::Caller::default()
            }),
            project_id: "calm-quiet-heron".to_string(),
            root: "/work".to_string(),
            ..v1::ResolveProjectRequest::default()
        })
        .await
        .unwrap();
    f.catch_up().await;
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(Arc::clone(&hosted));
    let run = api
        .create_run(one_shot("projects/calm-quiet-heron"))
        .await
        .unwrap();
    let name = format!("projects/calm-quiet-heron/runs/{ROOT}");
    assert_eq!(run.name, name);
    assert_eq!(run.session, SESSION);
    assert_eq!(run.engine, "projects/calm-quiet-heron/engines/claude-code");
    assert_eq!(run.mode, v1::run::Mode::OneShot as i32);
    assert_eq!(run.agent, "dev");
    assert!(run.end.is_none());
    let request = asked.lock().unwrap()[0].clone();
    let project = request.project.expect("its project");
    assert_eq!(
        (
            project.id.as_str(),
            project.harp.as_str(),
            project.root.as_str()
        ),
        ("calm-quiet-heron", "calm-quiet-heron", "/work")
    );
    assert_eq!(request.cwd, "/work/sub");
    assert_eq!(request.env.get("PATH").map(String::as_str), Some("/bin"));
    assert_eq!(request.request.run.prompt, "hi");
}

/// A one-shot under a user, not a project, is hosted with no project.
#[tokio::test]
async fn a_one_shot_outside_a_project_is_hosted_with_none() {
    let f = fixture();
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let run = api.create_run(one_shot("users/me")).await.unwrap();
    assert_eq!(run.name, format!("projects/calm-quiet-heron/runs/{ROOT}"));
    assert_eq!(run.engine, "claude-code");
    assert!(asked.lock().unwrap()[0].project.is_none());
}

/// A one-shot carries the title its request names and none when untitled.
#[tokio::test]
async fn a_one_shot_is_hosted_with_the_title_it_was_asked_for() {
    let f = fixture();
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let titled = v1::CreateRunRequest {
        title: "distill: fragment demo#x".to_string(),
        ..one_shot("users/me")
    };
    api.create_run(titled).await.unwrap();
    api.create_run(one_shot("users/me")).await.unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].request.title, "distill: fragment demo#x");
    assert_eq!(asked[1].request.title, "", "untitled unless asked");
}

/// A one-shot that ended before it was hosted answers its end (code and exit) and the notices said before, with no run to name.
#[tokio::test]
async fn a_one_shot_that_ended_before_it_was_hosted_is_answered_with_its_end() {
    let f = fixture();
    let (hosted, _) = one_shots(true);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let run = api.create_run(one_shot("users/me")).await.unwrap();
    assert_eq!(run.name, "users/me/runs/-");
    assert_eq!(run.notices.len(), 1);
    let end = run.end.expect("its end");
    assert_eq!(end.code, "runs-no-prompt");
    assert_eq!(end.exit, 48);
}

/// A one-shot in a project nobody registered is refused as not found, a malformed project name is refused as invalid, and nothing is hosted for either.
#[tokio::test]
async fn a_one_shot_in_a_project_nobody_named_is_not_found() {
    let f = fixture();
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let _: (_, v1::ProjectNotFound) = refused(api.create_run(one_shot("projects/far-heron")).await);
    let _: (_, v1::NameInvalid) = refused(api.create_run(one_shot("projects/")).await);
    assert!(asked.lock().unwrap().is_empty(), "nothing hosted");
}

/// A CreateRun with no mode is unimplemented and hosts nothing.
#[tokio::test]
async fn a_run_of_no_mode_is_not_served_yet() {
    let f = fixture();
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let answered = api
        .create_run(v1::CreateRunRequest {
            mode: v1::run::Mode::Unspecified as i32,
            ..one_shot("users/me")
        })
        .await;
    assert!(
        matches!(answered, Err(ApiError::Unimplemented { .. })),
        "{answered:?}"
    );
    assert!(asked.lock().unwrap().is_empty());
}

/// Step 10a U2: a preview is the dry run's, planned as a library read, never
/// hosted: with no library to read it fails, and nothing is hosted.
#[tokio::test]
async fn a_preview_is_planned_as_a_library_read_and_never_hosted() {
    let f = fixture();
    let (hosted, asked) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let answered = api
        .create_run(v1::CreateRunRequest {
            validate_only: true,
            ..one_shot("users/me")
        })
        .await;
    assert!(
        matches!(&answered, Err(ApiError::Failed { detail }) if detail.contains("reads no library")),
        "{answered:?}"
    );
    assert!(asked.lock().unwrap().is_empty());
}

/// GetRun and WatchRun of a run the daemon holds no record of are refused as not found.
#[tokio::test]
async fn a_run_it_does_not_host_is_not_found() {
    let f = fixture();
    let (hosted, _) = one_shots(false);
    let api = f.restarted().await.hosting_one_shots(hosted);
    let name = "projects/calm-quiet-heron/runs/nope".to_string();
    let (_, missing): (_, v1::RunNotFound) =
        refused(api.get_run(v1::GetRunRequest { name: name.clone() }).await);
    assert_eq!(missing.name, name);
    let watched = api
        .watch_run(v1::WatchRunRequest {
            name,
            ..Default::default()
        })
        .await;
    assert!(matches!(watched, Err(ApiError::Refused(_))), "not found");
}

/// A daemon wired with no one-shot host fails CreateRun instead of answering for nothing.
#[tokio::test]
async fn a_daemon_that_hosts_no_one_shot_fails_its_runs() {
    let f = fixture();
    let answered = f.api.create_run(one_shot("users/me")).await;
    assert!(
        matches!(answered, Err(ApiError::Failed { .. })),
        "{answered:?}"
    );
}

/// A run of the record: its session minted and its run enqueued, its turn
/// answered `HELLO`, as the launcher records them. Its name.
async fn a_run_of_the_record(f: &crate::server::tests::Fixture) -> String {
    use angzarr_embedded::CommandBookExt as _;
    f.api
        .resolve_project(crate::server::tests::resolve(
            crate::server::tests::COMMIT,
            "",
        ))
        .await
        .unwrap();
    f.catch_up().await;
    f.mint("amber-quiet-heron").await;
    let session = sessions::SessionName::parse(SESSION).unwrap().uid();
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&session, 1)),
        edition: None,
    };
    let enqueue = runs::EnqueueRun {
        face: None,
        session: session.clone(),
        incarnation: 1,
        mode: runs::RunMode::OneShot,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    };
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: Vec::new(),
        delivery: runs::TurnDelivery::Wake,
        requester: None,
        retry: false,
    };
    for command in [
        runs::RunCommand::from(enqueue),
        runs::RunCommand::from(queue),
    ] {
        f.world
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                cover.clone(),
                &command,
            ))
            .await
            .unwrap();
    }
    let completed = runs::RecordTurnConcluded {
        turn: 1,
        message_ids: Vec::new(),
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            answer: "HELLO".to_string(),
            ..Default::default()
        }),
    };
    f.world
        .record(sessions::fact_book(cover, &completed, "turn:r:1:concluded"))
        .await
        .unwrap();
    f.catch_up().await;
    let run = uuid::Uuid::from_slice(&runs::run_root(&session, 1).value).unwrap();
    format!("projects/calm-quiet-heron/runs/{run}")
}

/// How the run ended, recorded as its host records it: the exit fact with
/// `notices` notices said.
async fn reported(f: &crate::server::tests::Fixture, name: &str, notices: usize) {
    let run = name.rsplit('/').next().unwrap();
    let root = uuid::Uuid::parse_str(run).unwrap();
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    };
    let fact = runs::RecordRunExited {
        detail: String::new(),
        code: 0,
        signal: 0,
        diagnosis: runs::RunDiagnosis {
            notices: (0..notices)
                .map(|n| runs::RunDiagnostic {
                    code: format!("n{n}"),
                    args: Vec::new(),
                })
                .collect(),
            ..Default::default()
        },
    };
    f.world
        .record(sessions::fact_book(cover, &fact, "exit:r"))
        .await
        .unwrap();
    f.catch_up().await;
}

/// A run's watch, read to its end.
async fn told(mut watch: crate::RunStream) -> Vec<v1::RunEvent> {
    let mut told = Vec::new();
    while let Some(event) =
        tokio::time::timeout(std::time::Duration::from_secs(5), watch.next_event())
            .await
            .expect("the watch ends")
            .unwrap()
    {
        told.push(event);
    }
    told
}

/// A run is named and watched from the record, whichever daemon hosted it:
/// its session and engine as the index says them, its events from its own
/// stream, each at the sequence it came from, resumable from a position.
#[tokio::test]
async fn a_run_of_the_record_is_got_and_watched_from_its_stream() {
    let f = fixture();
    let name = a_run_of_the_record(&f).await;
    let api = &f.api;
    let got = api
        .get_run(v1::GetRunRequest { name: name.clone() })
        .await
        .unwrap();
    assert_eq!(
        (got.name.as_str(), got.session.as_str()),
        (name.as_str(), SESSION)
    );
    assert_eq!(got.engine, "claude-code");
    assert_eq!(got.mode, v1::run::Mode::OneShot as i32);
    stopped(&f, &name).await;
    reported(&f, &name, 1).await;
    let events = told(
        api.watch_run(v1::WatchRunRequest {
            name: name.clone(),
            ..Default::default()
        })
        .await
        .unwrap(),
    )
    .await;
    let kinds: Vec<_> = events
        .iter()
        .map(|e| match e.event {
            Some(v1::run_event::Event::Stop(_)) => "stop",
            Some(v1::run_event::Event::Told(_)) => "told",
            Some(v1::run_event::Event::Notice(_)) => "notice",
            Some(v1::run_event::Event::Reply(_)) => "reply",
            Some(v1::run_event::Event::End(_)) => "end",
            None => "none",
        })
        .collect();
    assert_eq!(kinds, ["stop", "notice", "reply", "end"], "{events:?}");
    assert_eq!(
        events[2].event,
        Some(v1::run_event::Event::Reply("HELLO".to_string()))
    );
    assert!(events[0].position < events[1].position, "{events:?}");
    // Resumed past the stop it heard: what follows, none twice, none lost.
    let resumed = told(
        api.watch_run(v1::WatchRunRequest {
            name: name.clone(),
            from_position: events[0].position + 1,
            ..Default::default()
        })
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(resumed, events[1..], "the stop is not told again");
    // The notice, the reply and the end are ONE page (pages are discrete):
    // they share a position, a client that heard the notice alone asks for
    // the page again and is told it whole, and one that heard all of it,
    // asking after it, is told nothing and the watch ends.
    let page = events[1].position;
    assert!(events[1..].iter().all(|e| e.position == page), "{events:?}");
    let again = told(
        api.watch_run(v1::WatchRunRequest {
            name: name.clone(),
            from_position: page,
            ..Default::default()
        })
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(again, events[1..], "the page is told whole");
    let past = told(
        api.watch_run(v1::WatchRunRequest {
            name,
            from_position: page + 1,
            ..Default::default()
        })
        .await
        .unwrap(),
    )
    .await;
    assert!(past.is_empty(), "nothing repeated: {past:?}");
}

/// The run is asked to stop, as its client's `RequestStop` records it.
async fn stopped(f: &crate::server::tests::Fixture, name: &str) {
    use angzarr_embedded::CommandBookExt as _;
    let run = name.rsplit('/').next().unwrap();
    let root = uuid::Uuid::parse_str(run).unwrap();
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    };
    f.world
        .handle(angzarr_embedded::v1::CommandBook::command_of(
            cover,
            &runs::RunCommand::from(runs::RequestStop {
                reason: "SIGTERM".to_string(),
                requester: None,
                cause: String::new(),
            }),
        ))
        .await
        .unwrap();
    f.catch_up().await;
}

/// The drain/`WatchRun` race (2026-11-15's flake): the one-shot's client
/// watches its run only once `CreateRun` has answered, so a drain asked in
/// between came first. A watch of a run of the record starts no work (OD-62
/// refuses NEW invocations), so the draining daemon serves it.
#[tokio::test]
async fn a_draining_daemon_serves_the_watch_of_a_run_of_its_record() {
    use crate::Calls;
    let f = fixture();
    let name = a_run_of_the_record(&f).await;
    let calls: &dyn Calls = &f.api;
    calls
        .stop_daemon(v1::StopDaemonRequest {
            drain: true,
            ..v1::StopDaemonRequest::default()
        })
        .await
        .unwrap();
    calls
        .watch_run(v1::WatchRunRequest {
            name,
            ..Default::default()
        })
        .await
        .map_err(|error| format!("{error:?}"))
        .expect("a draining daemon serves the watch of a run it holds");
}

/// A watch of a run the record does not hold is told the run is not found,
/// open or draining: nothing is started either way.
#[tokio::test]
async fn a_draining_daemon_answers_the_watch_of_a_run_not_of_its_record_not_found() {
    use crate::Calls;
    let f = fixture();
    let api = f.restarted().await;
    let calls: &dyn Calls = &api;
    calls
        .stop_daemon(v1::StopDaemonRequest {
            drain: true,
            ..v1::StopDaemonRequest::default()
        })
        .await
        .unwrap();
    let name = "projects/calm-quiet-heron/runs/nope".to_string();
    let watch = calls
        .watch_run(v1::WatchRunRequest {
            name: name.clone(),
            ..Default::default()
        })
        .await
        .map(|_| "a watch");
    let (_, missing): (_, v1::RunNotFound) = refused(watch);
    assert_eq!(missing.name, name);
}

/// A clock a test moves, for a liveness.
struct Ticking(std::sync::atomic::AtomicU64);

impl daemon_application::Monotonic for Ticking {
    fn now(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.0.load(std::sync::atomic::Ordering::SeqCst))
    }
}

/// A watch that names the holder it speaks for keeps that holder alive while it lives, and its lease's time starts when the watch ends; a watch that names none keeps nothing alive.
#[tokio::test]
async fn a_watch_naming_its_holder_keeps_it_alive_until_the_watch_ends() {
    use std::sync::atomic::Ordering;
    let f = fixture();
    let name = a_run_of_the_record(&f).await;
    let run = name.rsplit('/').next().unwrap().to_string();
    let clock = std::sync::Arc::new(Ticking(0.into()));
    let liveness = std::sync::Arc::new(daemon_application::Liveness::new(clock.clone()));
    let api = f.api.tracking(std::sync::Arc::clone(&liveness));
    let watching = |holder: &str| v1::WatchRunRequest {
        name: name.clone(),
        holder: holder.to_string(),
        ..Default::default()
    };
    let stream = api.watch_run(watching("frontend:7")).await.unwrap();
    clock.0.store(1000, Ordering::SeqCst);
    assert!(
        !liveness.is_silent(&run, "frontend:7", 30),
        "alive while its watch is open, whatever the time"
    );
    drop(stream);
    assert!(
        !liveness.is_silent(&run, "frontend:7", 30),
        "the lease's time starts when the watch ends"
    );
    clock.0.store(1031, Ordering::SeqCst);
    assert!(liveness.is_silent(&run, "frontend:7", 30), "and passes");
    let _anonymous = api.watch_run(watching("")).await.unwrap();
    assert!(
        liveness.is_silent(&run, "", 30),
        "a watch that names no holder keeps none"
    );
}
