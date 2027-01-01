//! The reactor `runner-processes` over the real application, with a host of the test's own that records what it is asked: a child's
//! start makes its key and starts its runner in the directory of the start; a start that cannot be made is the end of that run as one
//! that could not start; a run that is lost has a runner started that settles it; a runner that did not stop is ended by its session.

#![allow(
    clippy::disallowed_methods,
    reason = "a test looks at the files of its own directory"
)]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, EventMeta, EventRef, Uuid};
use angzarr_embedded::{Payload as _, SignedDuration};
use daemon_node::new_core::{NewCore, NewCoreSettings};
use session::domain::{SessionClient, SessionEvent, SessionRoot};
use session_app::{Admission, Making, Refused, RunnerStart, Runners};
use test_dir::TestDir;
use words_v2::domain::{Ending, Kind, Message, Place, Urgency, Waits};
use worker_v2::domain::{WorkerClient, WorkerRoot};

const LIMIT: Duration = Duration::from_secs(10);
const ORCHESTRATOR: &str = "amber-quiet-heron";

struct Fake;

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Ok(Admission {
            ways: Vec::new(),
            program: "claude".into(),
            model: "haiku".into(),
            effort: String::new(),
            permissions: String::new(),
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: vec![],
            denied: vec![],
            servers: vec![],
            place: Place::default(),
            waits: Waits {
                start: 120,
                stop: 10,
                settle: 60,
                first_retry: 5,
                longest_retry: 300,
                give_up_after: 3600,
                ask: 60,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
            leave_out: vec![],
            library_home: String::new(),
        })
    }
}

/// A hold that a test opens: whether it is open, and who waits for it.
type Held = Arc<(Mutex<bool>, std::sync::Condvar)>;

/// What the host was asked, in order: `start session run directory settles` and `end session run`.
#[derive(Default)]
struct Asked {
    calls: Mutex<Vec<String>>,
    fails: Mutex<Option<String>>,
    told: tokio::sync::Notify,
    /// What the host says of a run that is ended: whether a runner of it ever came.
    came: std::sync::atomic::AtomicBool,
    /// How many of the next endings fail, as one that does not go does.
    end_fails: std::sync::atomic::AtomicUsize,
    /// While it is closed an ending does not return: the process is not gone.
    end_held: Mutex<Option<Held>>,
}

impl Asked {
    /// The calls, once there are `count` of them: the host tells when, nobody polls.
    async fn calls_at_least(&self, count: usize) -> Vec<String> {
        loop {
            let told = self.told.notified();
            tokio::pin!(told);
            told.as_mut().enable();
            if self.calls().len() >= count {
                return self.calls();
            }
            told.await;
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Runners for Asked {
    fn start(&self, s: &RunnerStart, _: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!(
                "start {} {} {} {}",
                s.session, s.run, s.directory, s.settles
            ));
        self.told.notify_waiters();
        match self
            .fails
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    fn end(&self, session: &str, run: &str) -> Result<bool, String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("end {session} {run}"));
        self.told.notify_waiters();
        let held = self
            .end_held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(held) = held {
            let (open, wake) = &*held;
            let mut open_now = open.lock().unwrap_or_else(PoisonError::into_inner);
            while !*open_now {
                open_now = wake.wait(open_now).unwrap_or_else(PoisonError::into_inner);
            }
        }
        let fails = self.end_fails.load(std::sync::atomic::Ordering::SeqCst);
        if fails > 0 {
            self.end_fails
                .store(fails - 1, std::sync::atomic::Ordering::SeqCst);
            return Err("still running after it was killed".to_owned());
        }
        Ok(self.came.load(std::sync::atomic::Ordering::SeqCst))
    }
}

/// Keys that are made nowhere: the reactor is asked to end a runner, and nothing else.
struct NoKeys;

impl session_app::TakesBack for NoKeys {
    fn make(&self, _: &str, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn runner_gone(&self, _: &str) {}
    fn settler_gone(&self, _: &str) {}
    fn take_back(&self, _: &str) {}
    fn take_back_session(&self, _: &str) {}
}

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

async fn core(dir: &TestDir, host: Arc<Asked>) -> NewCore {
    core_on(
        dir,
        host,
        &worker_test_support::SharedClock::open(dir.path()).expect("a clock"),
    )
    .await
}

async fn core_on(
    dir: &TestDir,
    host: Arc<Asked>,
    clock: &worker_test_support::SharedClock,
) -> NewCore {
    let next = std::sync::atomic::AtomicU8::new(1);
    let clock = clock.clone();
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    NewCore::start_with(
        NewCoreSettings {
            file: dir.path().join("sessions.db"),
            doors: dir.path().join("session-doors"),
            fs: fs(),
            entropy: Arc::new(move || {
                Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])
            }),
            making: Arc::new(Fake),
            clock: Arc::new(clock),
            moments: Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments")),
            files: Arc::new(worker_app::NoFiles),
            runner_wait: Duration::from_secs(30),
            held_retry: Backoff {
                initial: SignedDuration::from_millis(50),
                multiplier: 1.6,
                max: SignedDuration::from_millis(200),
                jitter: 0.0,
            },
        },
        host,
    )
    .await
    .expect("the new core")
}

fn root(name: &str) -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(name)))
}

fn message(id: &str, from: &str) -> Message {
    Message {
        id: id.into(),
        text: format!("words of {id}"),
        urgency: Urgency::Wake,
        from: from.into(),
        accepted: angzarr_embedded::Timestamp::constant(1, 0),
        may_wake: true,
        place: 0,
    }
}

/// An orchestrator that works in a directory of its own, and a child of it that works in the same one.
async fn child_of_an_orchestrator(core: &NewCore, name: &str) {
    WorkerClient::new(core.app())
        .open_worker(root(ORCHESTRATOR))
        .name(ORCHESTRATOR.to_owned())
        .kind(Kind::Child)
        .role("default".to_owned())
        .orchestrator("boss".to_owned())
        .orchestrator_in_container(false)
        .project("/main".to_owned())
        .title(String::new())
        .message(message("m0", "boss"))
        .has_message(false)
        .directory("/orch/tree".to_owned())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("opened");
    WorkerClient::new(core.app())
        .open_child(root(ORCHESTRATOR))
        .name(name.to_owned())
        .role("default".to_owned())
        .message(message(&format!("c-{name}"), ORCHESTRATOR))
        .title(String::new())
        .commit(String::new())
        .same_directory(true)
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([2; 16])).within(LIMIT))
        .await
        .expect("a child is wanted");
}

async fn session_events(core: &NewCore, session: &str) -> Vec<SessionEvent> {
    core.app()
        .events(&Cover {
            aggregate: "session".to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::session_root(session))),
            edition: None,
        })
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| SessionEvent::from_any(any).ok())
        .collect()
}

/// Waits until the host was asked `count` times; a backstop fails the test.
async fn asked(host: &Asked, count: usize) -> Vec<String> {
    tokio::time::timeout(Duration::from_secs(30), host.calls_at_least(count))
        .await
        .unwrap_or_else(|_| panic!("the host was asked {:?}", host.calls()))
}

/// Waits until the session has recorded what `found` picks out. The reactor records it after the host is asked and nothing says when, so
/// this looks again at each change of the list, and at a backstop's pace; a held event (no runner is attached) is why the application is
/// never waited to be quiet.
async fn recorded<T>(
    core: &NewCore,
    session: &str,
    found: impl Fn(&[SessionEvent]) -> Option<T>,
) -> T {
    for _ in 0..800 {
        if let Some(it) = found(&session_events(core, session).await) {
            return it;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("not recorded: {:?}", session_events(core, session).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_childs_start_makes_its_key_and_starts_its_runner_where_the_start_says() {
    let dir = TestDir::new("runner-processes-start");
    let host = Arc::new(Asked::default());
    let core = core(&dir, Arc::clone(&host)).await;
    child_of_an_orchestrator(&core, "brisk-copper-moth").await;
    let calls = asked(&host, 1).await;
    assert_eq!(
        calls,
        ["start brisk-copper-moth.1 brisk-copper-moth.1.1 /orch/tree false"]
    );
    assert!(
        dir.path()
            .join("session-doors/brisk-copper-moth.1.1.door")
            .exists(),
        "the key stands in its file before the runner is started"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_cannot_be_made_is_the_end_of_that_run_as_one_that_could_not_start() {
    let dir = TestDir::new("runner-processes-refused");
    let host = Arc::new(Asked::default());
    *host.fails.lock().unwrap() = Some("no process".to_owned());
    let core = core(&dir, Arc::clone(&host)).await;
    child_of_an_orchestrator(&core, "brisk-copper-moth").await;
    asked(&host, 1).await;
    let ended = recorded(&core, "brisk-copper-moth.1", |events| {
        events.iter().find_map(|e| match e {
            SessionEvent::RunEnded(e) => Some((e.run.clone(), e.how)),
            _ => None,
        })
    })
    .await;
    assert_eq!(
        ended,
        ("brisk-copper-moth.1.1".to_owned(), Ending::CouldNotStart)
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_is_lost_has_a_runner_started_that_settles_it() {
    let dir = TestDir::new("runner-processes-lost");
    let host = Arc::new(Asked::default());
    let core = core(&dir, Arc::clone(&host)).await;
    child_of_an_orchestrator(&core, "brisk-copper-moth").await;
    asked(&host, 1).await;
    let session = SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(
        "brisk-copper-moth.1",
    )));
    SessionClient::new(core.app())
        .record_run_started(session.clone())
        .run("brisk-copper-moth.1.1")
        .conversation("c")
        .send_with(angzarr_embedded::SendOptions::new("started").within(LIMIT))
        .await
        .expect("the run started");
    SessionClient::new(core.app())
        .record_runner_gone(session)
        .run("brisk-copper-moth.1.1")
        .send_with(angzarr_embedded::SendOptions::new("gone").within(LIMIT))
        .await
        .expect("the runner is gone");
    let calls = asked(&host, 2).await;
    assert_eq!(
        calls[1], "start brisk-copper-moth.1 brisk-copper-moth.1.1  true",
        "{calls:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_does_not_stop_is_ended_by_its_session_and_the_loss_of_it_is_told() {
    let dir = TestDir::new("runner-processes-end");
    let host = Arc::new(Asked::default());
    let core = core(&dir, Arc::clone(&host)).await;
    child_of_an_orchestrator(&core, "brisk-copper-moth").await;
    asked(&host, 1).await;
    let reactor = session_app::default_runner_processes::DefaultRunnerProcesses {
        keys: Some(session_app::RunKeys::new(
            Arc::new(NoKeys),
            Arc::clone(&host) as Arc<dyn Runners>,
        )),
    };
    for why in [
        session::domain::RunnerEndWhy::DidNotStop,
        session::domain::RunnerEndWhy::DoesNotSettle,
    ] {
        let wanted = session::domain::RunnerEndWanted {
            run: "brisk-copper-moth.1.1".to_owned(),
            why,
        };
        let sent = ended_by(&reactor, &wanted).await;
        assert!(
            !sent,
            "{why:?}: the runner is gone, and the session is told so: a runner that settles is started then"
        );
    }
    assert_eq!(
        host.calls()[1..],
        [
            "end brisk-copper-moth.1 brisk-copper-moth.1.1",
            "end brisk-copper-moth.1 brisk-copper-moth.1.1"
        ]
    );
    core.shutdown(Duration::ZERO).await;
}

/// Whether the reactor sends nothing for the wish to end.
async fn ended_by(
    reactor: &session_app::default_runner_processes::DefaultRunnerProcesses,
    wanted: &session::domain::RunnerEndWanted,
) -> bool {
    use session_app::domain::{PolicyContext, ReactorContext, RunnerProcesses as _};
    let context = ReactorContext::new(
        PolicyContext::of(
            EventRef {
                stream: Some(Cover::default()),
                sequence: Some(angzarr_embedded::v1::Sequence { sequence: 1 }),
            },
            EventMeta::default(),
        ),
        Uuid::default(),
    );
    reactor
        .runner_end_wanted(wanted, &context)
        .await
        .expect("handled")
        .is_empty()
}

/// What the reactor sends for the wish to end, as the names of the facts.
async fn sent_for(
    reactor: &session_app::default_runner_processes::DefaultRunnerProcesses,
    wanted: &session::domain::RunnerEndWanted,
) -> String {
    use session_app::domain::{PolicyContext, ReactorContext, RunnerProcesses as _};
    let context = ReactorContext::new(
        PolicyContext::of(
            EventRef {
                stream: Some(Cover::default()),
                sequence: Some(angzarr_embedded::v1::Sequence { sequence: 1 }),
            },
            EventMeta::default(),
        ),
        Uuid::default(),
    );
    let outputs = reactor
        .runner_end_wanted(wanted, &context)
        .await
        .expect("handled")
        .into_outputs()
        .expect("outputs");
    format!("{outputs:?}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_did_not_come_in_time_is_never_come_only_if_no_runner_ever_held_the_lock_or_made_a_store(
) {
    use std::sync::atomic::Ordering;
    let dir = TestDir::new("runner-processes-never");
    let host = Arc::new(Asked::default());
    let core = core(&dir, Arc::clone(&host)).await;
    let reactor = session_app::default_runner_processes::DefaultRunnerProcesses {
        keys: Some(session_app::RunKeys::new(
            Arc::new(NoKeys),
            Arc::clone(&host) as Arc<dyn Runners>,
        )),
    };
    let wanted = session::domain::RunnerEndWanted {
        run: "brisk-copper-moth.1.1".to_owned(),
        why: session::domain::RunnerEndWhy::DidNotStart,
    };
    let (never, came) = {
        host.came.store(false, Ordering::SeqCst);
        let never = sent_for(&reactor, &wanted).await;
        host.came.store(true, Ordering::SeqCst);
        (never, sent_for(&reactor, &wanted).await)
    };
    // Both send one fact; what differs is which: the first ends the run as one that never came (the session's fold has it end), the
    // second says the runner is gone and a runner settles the run, which a process that came may have left an agent of.
    assert!(never.contains("RecordRunEnded"), "{never}");
    assert!(came.contains("RecordRunnerGone"), "{came}");
    core.shutdown(Duration::ZERO).await;
}

/// The reactor that ends runners, over `host`.
fn ending_reactor(
    host: &Arc<Asked>,
) -> session_app::default_runner_processes::DefaultRunnerProcesses {
    session_app::default_runner_processes::DefaultRunnerProcesses {
        keys: Some(session_app::RunKeys::new(
            Arc::new(NoKeys),
            Arc::clone(host) as Arc<dyn Runners>,
        )),
    }
}

/// A process that is not gone after the forced end is told as the runner's loss, as before: the settle time and the three losses lead
/// to the session's giving up, which the person is told. The reactor does not fail the event: three quick tries and a dead letter would
/// leave the session "ending" for good, with nothing that tells her.
#[tokio::test(flavor = "multi_thread")]
async fn an_ending_that_fails_is_told_as_the_loss_of_the_runner_and_not_as_a_failure_of_the_event()
{
    for why in [
        session::domain::RunnerEndWhy::DidNotStop,
        session::domain::RunnerEndWhy::DidNotStart,
    ] {
        let host = Arc::new(Asked::default());
        host.end_fails.store(1, std::sync::atomic::Ordering::SeqCst);
        let reactor = ending_reactor(&host);
        let wanted = session::domain::RunnerEndWanted {
            run: "brisk-copper-moth.1.1".to_owned(),
            why,
        };
        let sent = sent_for(&reactor, &wanted).await;
        assert!(sent.contains("RecordRunnerGone"), "{why:?}: {sent}");
        assert_eq!(host.calls().len(), 1, "{:?}", host.calls());
    }
}

/// The daemon is killed while the end of a runner is made: nothing says the run is over. The next daemon is given the wish again, ends
/// the runner, and the run is over.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_being_ended_when_the_daemon_is_killed_is_ended_by_the_next_daemon_and_its_run_is_over(
) {
    let dir = TestDir::new("runner-processes-killed-ending");
    let clock = worker_test_support::SharedClock::open(dir.path()).expect("a clock");
    let before = Arc::new(Asked::default());
    let held = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    *before.end_held.lock().expect("held") = Some(Arc::clone(&held));
    let first = core_on(&dir, Arc::clone(&before), &clock).await;
    child_of_an_orchestrator(&first, "brisk-copper-moth").await;
    asked(&before, 1).await;
    // The time of the start is over and no runner came: the end is wanted, and the host is in it.
    let moved = clock.clone();
    tokio::task::spawn_blocking(move || {
        moved.wait_for_sleepers(1).expect("the alarm clock waits");
        moved
            .advance(Duration::from_secs(130))
            .expect("the clock moves");
    })
    .await
    .expect("moved");
    asked(&before, 2).await;
    let events = session_events(&first, "brisk-copper-moth.1").await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::RunEnded(_))),
        "the process is not gone: {events:?}"
    );
    first.shutdown(Duration::ZERO).await;
    let after = Arc::new(Asked::default());
    let second = core_on(&dir, Arc::clone(&after), &clock).await;
    asked(&after, 1).await;
    recorded(&second, "brisk-copper-moth.1", |events| {
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::RunEnded(_)))
            .then_some(())
    })
    .await;
    assert_eq!(
        after.calls(),
        ["end brisk-copper-moth.1 brisk-copper-moth.1.1"]
    );
    *held.0.lock().expect("held") = true;
    held.1.notify_all();
    second.shutdown(Duration::ZERO).await;
}

/// The next daemon begins while the forced end of a runner takes long: it answers, and the door says what the matter is (it is catching
/// up with an end that is not done), instead of the daemon being silent until the process is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_finds_a_forced_end_that_takes_long_answers_and_its_door_says_what_the_matter_is(
) {
    let dir = TestDir::new("runner-processes-slow-ending-at-start");
    let clock = worker_test_support::SharedClock::open(dir.path()).expect("a clock");
    let before = Arc::new(Asked::default());
    let held = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    *before.end_held.lock().expect("held") = Some(Arc::clone(&held));
    let first = core_on(&dir, Arc::clone(&before), &clock).await;
    child_of_an_orchestrator(&first, "brisk-copper-moth").await;
    asked(&before, 1).await;
    let moved = clock.clone();
    tokio::task::spawn_blocking(move || {
        moved.wait_for_sleepers(1).expect("the alarm clock waits");
        moved
            .advance(Duration::from_secs(130))
            .expect("the clock moves");
    })
    .await
    .expect("moved");
    asked(&before, 2).await;
    first.shutdown(Duration::ZERO).await;
    // The next daemon is given the end again, and the process is still not gone.
    let after = Arc::new(Asked::default());
    let again = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    *after.end_held.lock().expect("held") = Some(Arc::clone(&again));
    let second = tokio::time::timeout(
        Duration::from_secs(30),
        core_on(&dir, Arc::clone(&after), &clock),
    )
    .await
    .expect("the daemon answers at its start although an end takes long");
    let failure = second
        .worker_keeper()
        .call(
            worker_ports::CallId::from("list"),
            worker_ports::WorkerCall::List,
        )
        .await
        .expect_err("not served while it catches up");
    let worker_ports::WorkerFailure::Unavailable { why } = failure else {
        panic!("{failure:?}");
    };
    assert!(why.contains("catching up"), "{why}");
    *again.0.lock().expect("held") = true;
    again.1.notify_all();
    *held.0.lock().expect("held") = true;
    held.1.notify_all();
    second.shutdown(Duration::ZERO).await;
}
