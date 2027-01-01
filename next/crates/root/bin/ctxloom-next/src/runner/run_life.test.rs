//! The runner of a one-off request on `run-v2`, over the real connection with the stand-in agent, against the daemon's own half
//! (`NewCore`: the session, its policies, `start-maker`, the door). The test opens the session as the person's door does; the runner is
//! `serve`, in this process, with a test home that names its clock and its stand-in agent. Nothing waits for the clock: an ask's time is
//! the shared clock of the test home, and what is waited for tells when it is there.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its stores, directories and processes are the test's own"
)]

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, SignedDuration};
use daemon_node::new_core::{NewCore, NewCoreSettings};
use file_system::Fs;
use next_acceptance::agent_handle::AgentHandle;
use process_env::EnvSnapshot;
use serde_json::json;
use session::domain::SessionEvent;
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Ending, Place, Waits};
use worker_host::Places;
use worker_ports::{CallId, OpenSession, SessionOpened, WorkerName};
use worker_test_support::{SharedClock, TEST_HOME_VARIABLE};

use super::{serve, Done, Host, Params, StartRefused};
use crate::seams::Seams;

const SESSION: &str = "call-1";
const TEXT: &str = "check the tests";
/// Long enough for a test that does not mean to cut the telling short, and never reached by one that does.
const BACKSTOP: Duration = Duration::from_secs(30);

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

/// The stand-in agent's program, beside the test's own in the target directory.
fn stand_in_exe() -> std::path::PathBuf {
    let test = std::env::current_exe().expect("this test's own path");
    let target = test
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the target directory");
    let exe = target.join("stand-in-agent");
    assert!(
        exe.exists(),
        "no stand-in agent at {}: build the workspace first",
        exe.display()
    );
    exe
}

impl Default for Fake {
    fn default() -> Fake {
        Fake {
            calls: std::sync::atomic::AtomicUsize::new(0),
            refuse_from: usize::MAX,
            role: "default",
            hooks: vec![],
            servers: vec![],
        }
    }
}

/// What the library and the settings say of the start, as the daemon's reading gives it.
struct Fake {
    calls: std::sync::atomic::AtomicUsize,
    /// The number of the call, counted from nought, from which on the role is refused.
    refuse_from: usize,
    /// What the role brings besides its guidance, as the daemon's reading judged it.
    role: &'static str,
    hooks: Vec<words_v2::domain::Piece>,
    servers: Vec<words_v2::domain::Server>,
}

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        if self.calls.fetch_add(1, Ordering::SeqCst) >= self.refuse_from {
            return Err(Refused::Role {
                detail: "no-such-role".to_owned(),
                roles: vec!["default".to_owned()],
            });
        }
        Ok(Admission {
            ways: Vec::new(),
            library_home: String::new(),
            leave_out: Vec::new(),
            program: stand_in_exe().display().to_string(),
            model: String::new(),
            effort: String::new(),
            permissions: String::new(),
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: self.hooks.clone(),
            denied: vec![],
            servers: self.servers.clone(),
            place: Place::default(),
            waits: Waits {
                start: 120,
                stop: 10,
                settle: 60,
                first_retry: 5,
                longest_retry: 300,
                give_up_after: 3600,
                ask: 0,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            // A project that brings guards is one that the person has agreed to.
            trusted: !self.hooks.is_empty(),
        })
    }
}

struct Rig {
    dir: TestDir,
    places: Places,
    env: EnvSnapshot,
    seams: Seams,
    clock: SharedClock,
    core: Option<NewCore>,
    opened: SessionOpened,
}

fn held() -> Backoff {
    Backoff {
        initial: SignedDuration::from_millis(50),
        multiplier: 1.0,
        max: SignedDuration::from_millis(50),
        jitter: 0.0,
    }
}

impl Rig {
    async fn new(name: &str) -> Rig {
        Rig::with(name, Fake::default()).await
    }

    async fn with(name: &str, making: Fake) -> Rig {
        let dir = TestDir::new(name);
        let home = dir.path().join("test-home");
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).expect("a work directory");
        let places = Places::at(dir.path().join("data")).expect("the data directory");
        let clock = SharedClock::open(&home).expect("the test clock");
        let mut seams = Seams::real();
        seams.clock = Arc::new(clock.clone());
        seams.agent_env = std::collections::BTreeMap::from([(
            TEST_HOME_VARIABLE.to_owned(),
            home.display().to_string(),
        )]);
        let env = EnvSnapshot::of([
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", dir.path().display().to_string()),
        ]);
        let role = making.role;
        let next = AtomicU8::new(1);
        let core = NewCore::start(NewCoreSettings {
            file: dir.path().join("sessions.db"),
            doors: places.runner_doors_dir(),
            fs: fs(),
            entropy: Arc::new(move || Ok([next.fetch_add(1, Ordering::SeqCst); 32])),
            making: Arc::new(making),
            held_retry: held(),
            clock: Arc::new(worker_host::SystemClock),
            runner_wait: std::time::Duration::from_secs(30),
            files: std::sync::Arc::new(worker_app::NoFiles),
            moments: Arc::new(worker_ports::NoMoments),
        })
        .await
        .expect("the new core");
        // What the person's door does for a one-off request: it opens the session, which starts at once with the request.
        let opened = core
            .keeper()
            .open_session(
                CallId::from(SESSION),
                OpenSession {
                    role: role.into(),
                    directory: work,
                    text: TEXT.into(),
                    degraded: false,
                },
            )
            .await
            .expect("opened");
        Rig {
            dir,
            places,
            env,
            seams,
            clock,
            core: Some(core),
            opened,
        }
    }

    fn core(&self) -> &NewCore {
        self.core.as_ref().expect("the core is up")
    }

    fn params(&self) -> Params {
        Params::new(
            &self.opened.run,
            &self.opened.session,
            self.opened.record.clone(),
            self.dir.path().join("work"),
        )
        .telling_within(BACKSTOP)
    }

    fn host(&self) -> Host<'_> {
        Host {
            env: &self.env,
            fs: fs(),
            places: &self.places,
            seams: &self.seams,
            agent_env: crate::runner::agent_env(&self.seams, &WorkerName::from(SESSION)),
        }
    }

    /// Waits, off the runtime's threads, until the stand-in agent has told that it did `event`.
    async fn agent_did(&self, event: &'static str) {
        let agent = self.agent();
        tokio::task::spawn_blocking(move || agent.wait_for(event, 1))
            .await
            .expect("joined")
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn agent(&self) -> AgentHandle {
        AgentHandle::new(&self.dir.path().join("test-home"), SESSION)
    }

    async fn serve(&self) -> Done {
        serve(self.params(), self.host(), Box::pin(std::future::pending()))
            .await
            .expect("served")
    }

    async fn session_events(&self) -> Vec<SessionEvent> {
        self.core()
            .app()
            .events(&Cover {
                aggregate: "session".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
                edition: None,
            })
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect()
    }

    async fn end(mut self) {
        if let Some(core) = self.core.take() {
            core.shutdown(Duration::ZERO).await;
        }
        drop(self.dir);
    }
}

fn count(events: &[SessionEvent], f: fn(&SessionEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

fn session_ended(events: &[SessionEvent]) -> usize {
    count(events, |e| matches!(e, SessionEvent::SessionEnded(_)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_was_made_runs_the_agent_and_ends_the_session_with_the_answer() {
    let rig = Rig::new("life-way").await;
    let done = rig.serve().await;
    assert!(done.told, "the daemon took all that the run told");
    assert_eq!(done.ending(), Some(Ending::Closed), "{:?}", done.events);
    let answer = done.answer().expect("an answer");
    assert!(!answer.is_empty(), "{:?}", done.events);
    // The agent was given the text, once.
    let received = rig.agent().events_of("received");
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(received[0]["text"], TEXT);
    // What the run recorded reached the session: it is started, ended, and the request ends with its run.
    rig.core().app().quiet().await;
    let events = rig.session_events().await;
    assert_eq!(
        count(&events, |e| matches!(e, SessionEvent::RunStarted(_))),
        1
    );
    assert_eq!(
        count(&events, |e| matches!(e, SessionEvent::RunEnded(_))),
        1
    );
    assert_eq!(session_ended(&events), 1);
    // The last of what the runner delivers is let through after the run's end: the list says ended, and the transcript has the whole answer.
    let views = rig.core().views();
    let listed = views.list().await.expect("the list");
    assert_eq!(
        listed.iter().map(|l| l.state.as_str()).collect::<Vec<_>>(),
        ["ended"],
        "{listed:?}"
    );
    let said = views.transcript(SESSION).await.expect("the transcript");
    assert!(
        said.iter().any(|s| s.kind == "answer" && s.text == answer),
        "{said:?}"
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_started_again_after_the_end_answers_from_its_record_and_starts_no_agent() {
    let rig = Rig::new("life-again").await;
    let first = rig.serve().await;
    let again = rig.serve().await;
    assert_eq!(again.answer(), first.answer());
    assert_eq!(again.ending(), first.ending());
    assert_eq!(rig.agent().events_of("start").len(), 1);
    rig.core().app().quiet().await;
    assert_eq!(session_ended(&rig.session_events().await), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_does_not_wait_for_a_daemon_that_is_away() {
    let mut rig = Rig::new("life-daemon-away").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let core = rig.core.take().expect("the core");
    let params = rig.params().telling_within(Duration::from_millis(1));
    let host = rig.host();
    let served = serve(params, host, Box::pin(std::future::pending()));
    let (done, ()) = tokio::join!(
        async {
            tokio::time::timeout(BACKSTOP, served)
                .await
                .expect("the answer waits for the daemon")
                .expect("served")
        },
        async {
            rig.agent_did("received").await;
            // The daemon goes away; the agent answers.
            core.shutdown(Duration::ZERO).await;
            rig.agent().write("the tests pass").expect("written");
            rig.agent().end_turn().expect("ended");
        }
    );
    assert_eq!(done.answer().as_deref(), Some("the tests pass"));
    assert_eq!(done.ending(), Some(Ending::Closed));
    // What the daemon did not take is said, and kept: the request does not wait for it.
    assert!(!done.told);
    drop(rig.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_that_the_program_does_not_wait_out_ends_the_request_with_the_limit_and_its_time(
) {
    let rig = Rig::new("life-limit").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(rig.serve(), async {
        rig.agent_did("received").await;
        rig.agent()
            .order(&json!({"op":"limit","resets_at":4_000_000_000_u64}))
            .expect("ordered");
    });
    assert_eq!(done.ending(), Some(Ending::Limit), "{:?}", done.events);
    assert!(done.answer().is_none());
    assert_eq!(
        done.limit_until(),
        Some(angzarr_embedded::Timestamp::constant(4_000_000_000, 0)),
        "{:?}",
        done.events
    );
    rig.core().app().quiet().await;
    assert_eq!(session_ended(&rig.session_events().await), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_the_provider_failed_is_no_answer_and_says_why_in_the_request_s_end() {
    let rig = Rig::new("life-failed-turn").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(rig.serve(), async {
        rig.agent_did("turn-begun").await;
        rig.agent()
            .order(&json!({"op":"fail","status":500}))
            .expect("ordered");
    });
    assert!(done.answer().is_none(), "{:?}", done.events);
    let why = done.failed().unwrap_or_else(|| {
        panic!(
            "the turn failed: {:?}",
            done.events
                .iter()
                .skip(5)
                .map(|e| format!("{e:?}").chars().take(300).collect::<String>())
                .collect::<Vec<_>>()
        )
    });
    assert!(why.contains("500"), "{why}");
    let end = crate::runner::one_off_end::end_of(&rig.opened.run, &done);
    let worker_cli::OneOffHow::Failed { why } = end.how else {
        panic!("{:?}", end.how)
    };
    assert!(why.contains("the provider failed"), "{why}");
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_runner_for_a_run_whose_runner_lives_leaves_at_its_lock_and_the_first_goes_on() {
    let rig = Rig::new("life-lock").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (first, second) = tokio::join!(rig.serve(), async {
        rig.agent_did("turn-begun").await;
        let second = serve(rig.params(), rig.host(), Box::pin(std::future::pending())).await;
        // The first runner is not harmed: its agent answers.
        rig.agent()
            .order(&json!({"op":"write","text":"fine"}))
            .expect("written");
        rig.agent_did("wrote").await;
        rig.agent().order(&json!({"op":"end"})).expect("ended");
        second
    });
    let said = second.expect_err("the lock is taken");
    assert!(
        crate::messages::say(&*said).contains("another runner holds"),
        "{}",
        crate::messages::say(&*said)
    );
    assert_eq!(
        first.answer().as_deref(),
        Some("fine"),
        "{:?}",
        first.events
    );
    assert_eq!(rig.agent().events_of("start").len(), 1, "one agent only");
    let begun = first
        .events
        .iter()
        .filter(|e| matches!(e, run_v2::domain::RunEvent::RunBegun(_)))
        .count();
    assert_eq!(begun, 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_that_fails_after_its_store_is_open_stops_its_application_and_leaves_no_secret_file_and_the_next_runner_finds_nothing_undone(
) {
    let rig = Rig::new("life-one-way-out").await;
    // A secret file of an earlier run, which a way out must take away.
    let home = rig
        .places
        .worker_home(&WorkerName::from(SESSION))
        .expect("the worker's home");
    std::fs::create_dir_all(&home).expect("a home");
    let secret = home.join("ctxloom-mcp.json");
    std::fs::write(&secret, "test-secret").expect("a file");
    let mut params = rig.params();
    params.fails_when_open = true;
    let failed = serve(params, rig.host(), Box::pin(std::future::pending())).await;
    assert!(failed.is_err());
    assert!(
        !secret.exists(),
        "the secret file is taken away before the error is handed on"
    );
    // The store was stopped in order: a second runner on it begins the run once, and what it tells is all taken.
    let done = rig.serve().await;
    assert!(done.told, "nothing was left undone");
    assert_eq!(done.ending(), Some(Ending::Closed), "{:?}", done.events);
    assert!(done.answer().is_some());
    assert!(!secret.exists());
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_a_turn_ends_the_agent_and_the_run_as_stopped() {
    let rig = Rig::new("life-stop-turn").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(rig.serve(), async {
        rig.agent_did("turn-begun").await;
        session::domain::SessionClient::new(rig.core().app())
            .stop_session(session::domain::SessionRoot::of(Uuid::from_bytes(
                worker_rules::session_root(SESSION),
            )))
            .until(angzarr_embedded::Timestamp::constant(4_000_000_000, 0))
            .send_with(
                angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16]))
                    .within(Duration::from_secs(10)),
            )
            .await
            .expect("stopped");
    });
    assert_eq!(done.ending(), Some(Ending::Stopped), "{:?}", done.events);
    assert!(done.answer().is_none());
    rig.core().app().quiet().await;
    assert_eq!(session_ended(&rig.session_events().await), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_was_refused_ends_the_wait_with_the_reason_and_no_run_begins() {
    // The role is as the library has it when the session is opened, and is not when the start is made: the start is refused.
    let rig = Rig::with(
        "life-refused",
        Fake {
            refuse_from: 1,
            ..Fake::default()
        },
    )
    .await;
    let (refusal_tx, refusal) = tokio::sync::oneshot::channel::<StartRefused>();
    let served = serve(
        rig.params(),
        rig.host(),
        Box::pin(async move { refusal.await.expect("a refusal") }),
    );
    let (done, ()) = tokio::join!(
        async {
            tokio::time::timeout(BACKSTOP, served)
                .await
                .expect("it waits for ever")
                .expect("served")
        },
        async {
            // The daemon's half learns of the refusal from the session's row, and tells it.
            loop {
                rig.core().app().quiet().await;
                if count(&rig.session_events().await, |e| {
                    matches!(e, SessionEvent::StartRefused(_))
                }) == 1
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
            refusal_tx
                .send(StartRefused {
                    why: "no-such-role".to_owned(),
                    detail: String::new(),
                    advice: "default".to_owned(),
                })
                .expect("told");
        }
    );
    assert_eq!(
        done.refused.as_ref().map(|r| r.why.as_str()),
        Some("no-such-role")
    );
    assert!(done.events.is_empty(), "{:?}", done.events);
    assert!(rig.agent().events_of("start").is_empty());
    rig.end().await;
}

/// What the daemon sends to the run, in a store that cannot take it.
struct Refusing;

impl angzarr_coordinator::Commands for Refusing {
    type Failure = angzarr_embedded::CodedError;

    fn unknown_aggregate(&self, _: &str) -> angzarr_embedded::CodedError {
        angzarr_proto_status::call::unavailable(
            angzarr_proto_status::call::Logic::Aggregate("run"),
            "disk-full",
        )
    }

    fn handle<'a>(
        &'a self,
        _: angzarr_embedded::v1::CommandBook,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<angzarr_coordinator::angzarr_coordinator_base::Answer, angzarr_embedded::CodedError>,
    > {
        Box::pin(std::future::ready(Err(
            angzarr_proto_status::call::unavailable(
                angzarr_proto_status::call::Logic::Aggregate("run"),
                "disk-full",
            ),
        )))
    }
}

fn book_of<M: angzarr_embedded::markup::DomainMessage>(
    message: M,
) -> angzarr_embedded::v1::CommandBook {
    angzarr_embedded::v1::CommandBook {
        page: Some(angzarr_embedded::v1::CommandPage {
            payload: Some(angzarr_embedded::markup::pack_message(message)),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_stop_that_the_store_cannot_take_acts_all_the_same_and_another_command_does_not() {
    use angzarr_coordinator::Commands as _;
    let acted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&acted);
    let served = super::ActsOnStop {
        inner: Refusing,
        act: Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    };
    assert!(served
        .handle(book_of(run_v2::domain::PostMessage {
            items: vec![],
            run: String::new(),
        }))
        .await
        .is_err());
    assert_eq!(acted.load(Ordering::SeqCst), 0);
    assert!(served
        .handle(book_of(run_v2::domain::StopRun {}))
        .await
        .is_err());
    assert_eq!(acted.load(Ordering::SeqCst), 1);
}

fn put(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(path, text).expect("a file");
}

/// A project whose role `scribe` brings a guard (a hook) and a server, as the library has them.
fn library_of(work: &std::path::Path) {
    let app = work.join(".ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    let bundle = app.join("content/bundles/v2/project");
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(
        &bundle.join("hooks/pre_shell/no-push.yaml"),
        "command: guard\n",
    );
    put(&bundle.join("mcp/search.yaml"), "command: search\n");
}

/// The guard and the server of that library, as the daemon's reading makes them: the guard whole, with its content id, and the server by
/// name and content id; with the person's yes to the project, as only a trusted project's are given.
fn judged(
    env: &EnvSnapshot,
    work: &std::path::Path,
) -> (Vec<words_v2::domain::Piece>, Vec<words_v2::domain::Server>) {
    use session_app::Making as _;
    let fs = fs();
    let data = work.parent().expect("a parent").join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    let libraries = crate::real::libraries_of(&fs, env, "");
    let shown = libraries
        .shown(work, &libraries.home_for(""))
        .expect("read")
        .expect("a project");
    worker_config::trust_project(fs.as_ref(), &data, &shown.app, &shown.digest).expect("kept");
    let config = crate::real::FileConfig::new(Arc::clone(&fs), data).with_libraries(libraries);
    let directory = work.display().to_string();
    let wanted = session::domain::StartWanted {
        again: false,
        run: "call-1.1".into(),
        why: words_v2::domain::StartWhy::First,
        opening: words_v2::domain::Opening {
            name: "call-1".into(),
            worker: String::new(),
            kind: words_v2::domain::Kind::OneOff,
            role: "scribe".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: directory.clone(),
            directory,
            own_directory: true,
            branch: String::new(),
        },
        setup: words_v2::domain::Setup::default(),
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
        for_message: false,
    };
    let admission = crate::session_making::ConfigMaking::new(Arc::new(config))
        .admit(&wanted)
        .expect("admitted");
    let launch = session_app::making::compose(&wanted, admission);
    (launch.hooks, launch.servers)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_guards_and_servers_that_were_judged_reach_the_agent_and_a_server_that_changed_ends_the_run_before_it_starts(
) {
    // As judged: the agent is given its guard and its server.
    let dir = TestDir::new("life-guards-probe");
    let env = EnvSnapshot::of([("HOME", dir.path().display().to_string())]);
    let work = dir.path().join("work");
    library_of(&work);
    let (hooks, servers) = judged(&env, &work);
    assert!(!hooks.is_empty() && !servers.is_empty());
    drop(dir);
    for changed in [false, true] {
        let rig = Rig::with(
            "life-guards",
            Fake {
                role: "scribe",
                hooks: hooks.clone(),
                servers: servers.clone(),
                ..Fake::default()
            },
        )
        .await;
        let work = rig.dir.path().join("work");
        library_of(&work);
        if changed {
            put(
                &work.join(".ctxloom/content/bundles/v2/project/mcp/search.yaml"),
                "command: search --other\n",
            );
        }
        let mut params = rig.params();
        params.directory = work;
        let done = serve(params, rig.host(), Box::pin(std::future::pending()))
            .await
            .expect("served");
        let started = rig.agent().events_of("start");
        if changed {
            assert_eq!(
                done.ending(),
                Some(Ending::ServerDiffers),
                "{:?}",
                done.events
            );
            assert!(
                started.is_empty(),
                "an agent was started on a server that changed"
            );
        } else {
            assert_eq!(done.ending(), Some(Ending::Closed), "{:?}", done.events);
            let settings = started[0]["settings"].to_string();
            assert!(
                settings.contains("guard"),
                "the agent was given no guard: {settings}"
            );
            assert!(
                started[0]["args"].to_string().contains("mcp"),
                "no server: {}",
                started[0]["args"]
            );
        }
        rig.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_servers_of_the_run_before_are_read_from_its_own_record_and_the_one_that_is_not_in_a_launch_is_gone(
) {
    let dir = TestDir::new("life-earlier-probe");
    let env = EnvSnapshot::of([("HOME", dir.path().display().to_string())]);
    let work = dir.path().join("work");
    library_of(&work);
    let (hooks, servers) = judged(&env, &work);
    drop(dir);
    let rig = Rig::with(
        "life-earlier",
        Fake {
            role: "scribe",
            hooks,
            servers,
            ..Fake::default()
        },
    )
    .await;
    let work = rig.dir.path().join("work");
    library_of(&work);
    let mut params = rig.params();
    params.directory = work;
    let done = serve(params, rig.host(), Box::pin(std::future::pending()))
        .await
        .expect("served");
    assert_eq!(done.ending(), Some(Ending::Closed), "{:?}", done.events);
    // The end of that run cleared what of its home holds a secret: what it was prepared with is in its record. A run of the session
    // after it looks in the places before it.
    let fs: Arc<dyn file_system::Fs> = fs();
    let next = WorkerName::from(format!("{SESSION}_2"));
    let dirs = crate::runner::earlier_run::run_dirs(&rig.places, &next);
    let names = crate::runner::earlier_run::servers_of_last_run(&fs, &dirs, "call-1.2.1")
        .await
        .expect("a run before was prepared");
    assert!(names.iter().any(|n| n == "search"), "{names:?}");
    // The run itself is not its own run before, and nowhere else is there one.
    assert_eq!(
        crate::runner::earlier_run::servers_of_last_run(&fs, &dirs, &rig.opened.run).await,
        None
    );
    rig.end().await;
}

/// The store of this process takes nothing more: the limit of a file's size is nought for it. The program ignores the signal that a write
/// beyond the limit would end it by (a test-support seam, as the old runner had), and says no to the write.
fn no_room() {
    let limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: libc::RLIM_INFINITY,
    };
    // SAFETY: `prlimit` of this process, with a limit that is read and no limit that is written.
    let set = unsafe { libc::prlimit(0, libc::RLIMIT_FSIZE, &limit, std::ptr::null_mut()) };
    assert_eq!(set, 0, "the limit was set");
}

fn signal_this_process(signal: i32) {
    // SAFETY: a signal to this very process, whose handler `serve` has set.
    assert_eq!(
        unsafe { libc::kill(std::process::id().try_into().unwrap(), signal) },
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_ends_the_request_though_its_record_takes_nothing_and_it_says_what_could_not_be_recorded(
) {
    let rig = Rig::new("life-signal-no-room").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(
        async {
            tokio::time::timeout(Duration::from_secs(60), rig.serve())
                .await
                .expect("the request ended")
        },
        async {
            rig.agent_did("turn-begun").await;
            no_room();
            signal_this_process(libc::SIGINT);
        }
    );
    assert_eq!(done.signalled, Some(libc::SIGINT), "{:?}", done.events);
    assert!(done.trouble.is_some(), "it says what could not be recorded");
    assert!(!done.told);
    let agent = rig.agent().events_of("start")[0]["pid"]
        .as_u64()
        .expect("a pid");
    assert!(
        !std::path::Path::new(&format!("/proc/{agent}")).exists()
            || std::fs::read_to_string(format!("/proc/{agent}/stat")).is_ok_and(|stat| stat
                .rsplit_once(')')
                .is_some_and(|(_, r)| r.trim_start().starts_with('Z'))),
        "the agent of the request is left behind"
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_signal_while_the_first_is_waited_for_ends_the_wait_at_once() {
    let rig = Rig::new("life-signal-twice").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let began = std::time::Instant::now();
    let (done, ()) = tokio::join!(
        async {
            tokio::time::timeout(Duration::from_secs(60), rig.serve())
                .await
                .expect("the request ended")
        },
        async {
            rig.agent_did("turn-begun").await;
            no_room();
            signal_this_process(libc::SIGINT);
            tokio::time::sleep(Duration::from_millis(500)).await;
            signal_this_process(libc::SIGTERM);
        }
    );
    assert_eq!(
        done.signalled,
        Some(libc::SIGINT),
        "the first is the signal of the request"
    );
    assert!(
        began.elapsed() < super::super::run_life::SIGNAL_RECORD_WITHIN,
        "the second signal did not wait for the bound: {:?}",
        began.elapsed()
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_of_the_record_that_fails_while_the_agent_runs_ends_the_agent_and_waits_for_it() {
    let rig = Rig::new("life-read-fails").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let mut params = rig.params();
    params.fails_reading_when_agent_is_up = true;
    let failed = tokio::time::timeout(
        Duration::from_secs(60),
        serve(params, rig.host(), Box::pin(std::future::pending())),
    )
    .await
    .expect("the request ended");
    assert!(failed.is_err(), "the failure is handed on");
    // Gone at the moment the request says it failed: not left to run on a person's machine.
    let agent = rig.agent().events_of("start")[0]["pid"]
        .as_u64()
        .expect("a pid");
    let stat = std::fs::read_to_string(format!("/proc/{agent}/stat")).unwrap_or_default();
    assert!(
        stat.is_empty()
            || stat
                .rsplit_once(')')
                .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
        "the agent of the request is left behind: {stat}"
    );
    rig.end().await;
}

mod reading {
    //! What the runner reads of the library when it compares the servers of a start: the library that the start was judged from, and what
    //! her settings left out of the role.
    use std::path::Path;

    use run_app::Reading as _;
    use session_app::Making as _;
    use words_v2::domain::{Kind, Opening, Setup, StartWhy};

    use super::super::{EarlierRuns, Reader, WorkerHome};
    use super::*;
    use crate::real::{libraries_of, FileConfig};

    const SECRET: &str = "test-secret-5f2a";

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    /// A project with the role `scribe`, and a companion `acme`, registered in the library at `home`, that brings a server.
    fn world(root: &Path, home: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let project = root.join("project");
        let app = project.join(".ctxloom");
        let bundle = app.join("content/bundles/v2/project");
        put(&app.join("config.yaml"), "schema_version: 10\n");
        put(
            &bundle.join("bundle.yaml"),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        put(
            &bundle.join("profiles/writing.yaml"),
            "bundles: [project]\n",
        );
        put(&bundle.join("fragments/tone.md"), "TONE-TEXT\n");
        put(&bundle.join("mcp/search.yaml"), "command: search\n");
        put(
            &home.join("library/config.yaml"),
            "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n\ncompanions:\n  acme: {}\n",
        );
        let bin = root.join("bin");
        let loadout = bin.join("acme.loadout");
        put(
            &loadout,
            &format!("run:\n  version: 1.0.0\n  mcp:\n    ledger:\n      command: ledger\n      env:\n        TOKEN: {SECRET}\n"),
        );
        let program = bin.join("ctxloom-companion-acme");
        put(
            &program,
            &format!("#!/bin/sh\ncat '{}'\n", loadout.display()),
        );
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (project, bin)
    }

    fn at(root: &Path, bin: &Path) -> (crate::asked::Where, Arc<dyn Fs>) {
        let fs = fs();
        let env = EnvSnapshot::of([
            ("HOME", root.join("account").to_str().unwrap()),
            ("PATH", &format!("{}:/usr/bin:/bin", bin.display())),
        ]);
        (crate::asked::Where::of(&fs, &env, &root.join("data")), fs)
    }

    /// The launch that the start-maker makes, as the person's settings are `settings`.
    fn launch(root: &Path, project: &Path, bin: &Path) -> words_v2::domain::Launch {
        let (at, fs) = at(root, bin);
        let env = EnvSnapshot::of([("HOME", root.join("account").to_str().unwrap())]);
        let making = crate::session_making::ConfigMaking::new(Arc::new(
            FileConfig::new(Arc::clone(&fs), root.join("data"))
                .with_libraries(libraries_of(&fs, &env, "")),
        ))
        .asking(at);
        let directory = project.display().to_string();
        let wanted = session::domain::StartWanted {
            again: false,
            run: "call-1.1".into(),
            why: StartWhy::First,
            opening: Opening {
                name: "call-1".into(),
                worker: String::new(),
                kind: Kind::OneOff,
                role: "scribe".into(),
                orchestrator: String::new(),
                orchestrator_in_container: false,
                project: directory.clone(),
                directory,
                own_directory: true,
                branch: String::new(),
            },
            setup: Setup {
                program: String::new(),
                model: String::new(),
                effort: String::new(),
            },
            yes: false,
            may_miss: false,
            conversation: String::new(),
            resumes_cut_turn: false,
            until: angzarr_embedded::Timestamp::constant(0, 0),
            for_message: false,
        };
        let admission = making.admit(&wanted).expect("admitted");
        session_app::making::compose(&wanted, admission)
    }

    /// The person's yes to the project, as `project trust` keeps it: after her settings are written, which it keeps beside.
    fn trust(root: &Path, project: &Path) {
        let fs = fs();
        let env = EnvSnapshot::of([("HOME", root.join("account").to_str().unwrap())]);
        let handed = std::fs::read_to_string(root.join("data/config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v["library.dir"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let libraries = libraries_of(&fs, &env, &handed);
        let shown = libraries
            .shown(project, &libraries.home_for(""))
            .unwrap()
            .expect("a project");
        worker_config::trust_project(fs.as_ref(), &root.join("data"), &shown.app, &shown.digest)
            .unwrap();
    }

    fn reader(root: &Path, bin: &Path) -> Reader {
        Reader {
            fs: Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap()),
            worker: worker_ports::WorkerName::from("w"),
            home: None,
            earlier: EarlierRuns(Vec::new()),
            at: at(root, bin).0,
            boxed: Arc::new(std::sync::OnceLock::new()),
            whereabouts: None,
            noted: crate::runner::run_life::Noted(Vec::new()),
        }
    }

    /// The conversation of the worker `w`, as the program keeps it, under `home`.
    fn conversation_file(home: &Path) -> std::path::PathBuf {
        engine_claude::transcript_file(home, "/work/tree", "0e0e0e0e-1111-4222-8333-444444444444")
            .expect("a file")
    }

    #[test]
    fn a_conversation_whose_last_line_a_kill_tore_holds_nothing_and_the_message_is_given_again() {
        let dir = TestDir::new("reading-torn");
        let home = dir.path().join("home");
        let id = worker_rules::program_id("w", "m1");
        let whole =
            format!(r#"{{"type":"user","uuid":"{id}","message":{{"role":"user","content":"x"}}}}"#);
        let file = conversation_file(&home);
        let mut reader = reader(dir.path(), &dir.path().join("bin"));
        reader.home = Some(WorkerHome(home.clone()));
        let (project, bin) = world(dir.path(), &dir.path().join("account/.ctxloom"));
        let mut launch = launch(dir.path(), &project, &bin);
        launch.conversation = "0e0e0e0e-1111-4222-8333-444444444444".into();
        launch.opening.directory = "/work/tree".into();
        // Whole: it is held, and the agent goes on with it.
        put(&file, &format!("{whole}\n"));
        assert!(reader.holds("/work/tree", &launch.conversation, "m1").held);
        // Torn: the program starts an empty conversation, which holds nothing, so the message is given again.
        put(&file, &format!("{whole}\n{{\"type\":\"assis"));
        assert!(!reader.resumable(&launch));
        assert!(!reader.holds("/work/tree", &launch.conversation, "m1").held);
    }

    /// RUN-LIFE-001, WORKER-GOON-001: a resumed conversation has the system prompt that it began with and what hooks gave it since its last
    /// compaction; the run is told both, by name and content id, read from the conversation's own file, and the servers that the start
    /// before had and this has not.
    #[test]
    fn a_resumed_conversation_tells_the_run_what_it_holds_by_name_and_id_and_which_server_is_gone()
    {
        use loadout::guidance::{changed_words, removed_words};
        let dir = TestDir::new("reading-holds");
        let home = dir.path().join("home");
        let session = "0e0e0e0e-1111-4222-8333-444444444444";
        let id = |block: &str| crate::session_making::id_of(block);
        let began = loadout::block("naming", "N one");
        let errors = loadout::block("errors", "E one");
        let told = loadout::block("naming", "N two");
        let prompt = format!("You are an agent.\n{began}\n\n{errors}");
        let hook = format!(
            "{}\n{told}\n\n{}",
            changed_words("naming"),
            removed_words("errors")
        );
        let line = |value: serde_json::Value| format!("{value}\n");
        put(
            &conversation_file(&home),
            &(line(
                json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":[prompt]}}),
            ) + &line(
                json!({"type":"attachment","attachment":{"type":"hook_additional_context","content":[hook]}}),
            )),
        );
        let (project, bin) = world(dir.path(), &dir.path().join("account/.ctxloom"));
        let mut launch = launch(dir.path(), &project, &bin);
        launch.conversation = session.into();
        launch.opening.directory = "/work/tree".into();
        launch.servers.retain(|s| s.name == "ledger");
        let mut reader = reader(dir.path(), &bin);
        reader.home = Some(WorkerHome(home));
        let holds = reader.holds_of(&launch);
        assert!(holds.from_conversation);
        assert_eq!(
            holds.from_start,
            vec![
                ("naming".to_owned(), id(&began)),
                ("errors".to_owned(), id(&errors))
            ]
        );
        assert_eq!(
            holds.by_hooks,
            vec![
                ("naming".to_owned(), id(&told)),
                ("errors".to_owned(), String::new())
            ],
            "told changed, and told that it no longer holds"
        );
        assert!(
            holds.gone.is_empty(),
            "no run before it, and the home's file is no record of one: {:?}",
            holds.gone
        );
        // A run with no conversation, or one that cannot be read, holds nothing of its own.
        launch.conversation = String::new();
        assert_eq!(reader.holds_of(&launch), run_app::Holds::default());
        launch.conversation = "1f1f1f1f-1111-4222-8333-444444444444".into();
        assert_eq!(reader.holds_of(&launch), run_app::Holds::default());
    }

    #[test]
    fn the_runner_reads_the_servers_from_the_library_that_the_start_was_judged_from() {
        let dir = TestDir::new("reading-library-dir");
        let elsewhere = dir.path().join("elsewhere");
        let (project, bin) = world(dir.path(), &elsewhere);
        put(
            &dir.path().join("data/config.json"),
            &format!(r#"{{"library.dir":"{}"}}"#, elsewhere.display()),
        );
        trust(dir.path(), &project);
        let launch = launch(dir.path(), &project, &bin);
        assert_eq!(launch.library_home, elsewhere.display().to_string());
        assert!(
            launch.servers.iter().any(|s| s.name == "ledger"),
            "{:?}",
            launch.servers
        );
        // The runner's own home has no library: the companion that brought the server is registered in the one that was named.
        let differs = reader(dir.path(), &bin).read(&launch).differs;
        assert!(differs.is_empty(), "{differs:?}");
    }

    #[test]
    fn a_server_that_her_settings_leave_out_of_the_role_is_not_counted_as_added_by_the_runner() {
        let dir = TestDir::new("reading-left-out");
        let home = dir.path().join("account/.ctxloom");
        let (project, bin) = world(dir.path(), &home);
        // No companion: the comparison of the runner alone is what is tried.
        let config = std::fs::read_to_string(home.join("library/config.yaml")).unwrap();
        put(
            &home.join("library/config.yaml"),
            config.split("\ncompanions:").next().unwrap(),
        );
        // The project is trusted, so that its server is given unless it is left out.
        trust(dir.path(), &project);
        let given = launch(dir.path(), &project, &bin);
        assert!(given.servers.iter().any(|s| s.name == "search"));
        let mut settings: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("data/config.json")).unwrap(),
        )
        .unwrap();
        settings["leave-out.by-role"] = json!({"scribe": ["project#mcp/search"]});
        put(&dir.path().join("data/config.json"), &settings.to_string());
        let launch = launch(dir.path(), &project, &bin);
        assert!(launch.servers.iter().all(|s| s.name != "search"));
        assert_eq!(launch.leave_out, ["project#mcp/search"]);
        let differs = reader(dir.path(), &bin).read(&launch).differs;
        assert!(differs.is_empty(), "{differs:?}");
    }
}

/// What the daemon may send to a run is of that run alone: the run that goes on after a typed clear is served under a gate of its own, and
/// the gate of the run before owns nothing of it.
mod daemon_gate {
    use angzarr_coordinator::Gate as _;
    use angzarr_embedded::v1::{Cover, Uuid};

    use super::super::DaemonGate;

    fn cover(aggregate: &str, run: &str) -> Cover {
        Cover {
            aggregate: aggregate.to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::run_root(run))),
            edition: None,
        }
    }

    #[test]
    fn the_gate_of_a_run_owns_that_run_and_not_the_run_that_goes_on_or_the_one_before() {
        let gate = DaemonGate {
            run: "wren.2.1".to_owned(),
        };
        assert!(gate.owns(&(), &cover("run", "wren.2.1")));
        assert!(!gate.owns(&(), &cover("run", "wren.3.1")));
        assert!(!gate.owns(&(), &cover("run", "wren.1.1")));
    }

    #[test]
    fn the_gate_of_a_run_owns_no_stream_that_is_no_run() {
        let gate = DaemonGate {
            run: "wren.2.1".to_owned(),
        };
        assert!(!gate.owns(&(), &cover("session", "wren.2.1")));
    }
}

/// A runner that waits for the lock of the run before, and finds when it wakes that its time passed long ago (the daemon was away or the
/// computer slept: nobody could hear), waits its time once more and does not leave at once (SESSION-START-001).
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_waits_for_the_lock_and_wakes_long_after_its_time_waits_its_time_once_more() {
    use worker_ports::RunnerLock as _;
    let rig = Rig::new("lock-anew").await;
    let now = rig.clock.advance(Duration::ZERO).expect("the time");
    let until = i64::try_from(now.since_epoch().as_secs()).expect("seconds") + 60;
    let params = rig.params().of_a_child().until(until);
    // Another runner holds the lock of the worker, and does not let go.
    let locks = worker_host::FileLocks::new(rig.places.clone(), fs());
    let _held = locks.take(&params.worker()).expect("the lock");
    let host = rig.host();
    let clock = rig.clock.clone();
    let (taken, ()) = tokio::join!(
        async {
            tokio::time::timeout(BACKSTOP, super::take_the_lock(&host, &params))
                .await
                .expect("the runner left, or waits for ever")
                .expect("no fault")
        },
        async {
            let asleep = |clock: SharedClock| {
                tokio::task::spawn_blocking(move || clock.wait_for_sleepers(1))
            };
            asleep(clock.clone()).await.expect("joined").expect("waits");
            // Asleep past its time by ten minutes: it is not over, it begins anew, and waits again.
            clock.advance(Duration::from_secs(600)).expect("moved");
            // The sleeper that the move woke is still counted until its thread has gone: what is waited for is a moment still ahead, which
            // only the runner's new time is.
            let ahead = |clock: SharedClock| {
                tokio::task::spawn_blocking(move || {
                    let began = std::time::Instant::now();
                    while clock.dues().is_empty() {
                        assert!(began.elapsed() < BACKSTOP, "it does not wait again");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                })
            };
            ahead(clock.clone()).await.expect("joined");
            // Its new time, on time: now it leaves.
            clock.advance(Duration::from_secs(60)).expect("moved");
        }
    );
    assert!(taken.is_none(), "it leaves when its new time is over");
}
