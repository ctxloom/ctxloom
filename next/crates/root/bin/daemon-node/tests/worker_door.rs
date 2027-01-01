//! The person's calls on the workers of the new core: each is a command of the page's `worker`, from the person, and the answer is the
//! aggregate's, whole. A call repeated under the same id is the same answer; a refusal has its code and what to do.

use angzarr_embedded::Payload as _;
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::SignedDuration;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Place, Waits};
use worker_ports::{CallId, WorkerCall, WorkerFailure};

struct Fake(bool);

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        if !self.0 {
            return Err(Refused::Role {
                detail: "no-such-role".into(),
                roles: vec!["developer".into()],
            });
        }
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

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

/// A named moment that holds every thread that reaches it until it is opened, and counts the arrivals: the race of a test is made by it,
/// never by a wait. A moment that is never opened holds for ever, which is a process that was killed there.
struct Gate {
    name: &'static str,
    state: std::sync::Mutex<(usize, bool)>,
    changed: std::sync::Condvar,
}

impl Gate {
    fn at(name: &'static str) -> Arc<Gate> {
        Arc::new(Gate {
            name,
            state: std::sync::Mutex::new((0, false)),
            changed: std::sync::Condvar::new(),
        })
    }

    fn open(&self) {
        self.state.lock().expect("state").1 = true;
        self.changed.notify_all();
    }

    /// Until `n` have arrived: what is waited for is the hold itself, which the test then acts in.
    async fn arrived(&self, n: usize) {
        while self.state.lock().expect("state").0 < n {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl worker_ports::Moments for Gate {
    fn reached(&self, moment: worker_ports::Moment) {
        if moment.name() != self.name {
            return;
        }
        let mut state = self.state.lock().expect("state");
        state.0 += 1;
        while !state.1 {
            state = self.changed.wait(state).expect("state");
        }
    }
}

async fn core(dir: &TestDir, role_there: bool) -> NewCore {
    core_with(dir, role_there, None).await
}

async fn core_with(dir: &TestDir, role_there: bool, gate: Option<Arc<Gate>>) -> NewCore {
    core_full(dir, role_there, gate, Arc::new(session_app::NoRunners)).await
}

/// A host in which no runner ever takes a lock: what the real host tells by the file that a runner writes of itself.
struct NoLock;

impl session_app::Runners for NoLock {
    fn start(
        &self,
        _: &session_app::RunnerStart,
        _: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        Ok(())
    }

    fn end(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }

    fn runner_took_lock(&self, _: &str, _: &str) -> bool {
        false
    }
}

/// A host in which no runner has begun and the lock of every session is free: a start whose runner is not yet there.
struct FreeLock;

impl session_app::Runners for FreeLock {
    fn start(
        &self,
        _: &session_app::RunnerStart,
        _: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        Ok(())
    }

    fn end(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }

    fn lock_is_free(&self, _: &str) -> bool {
        true
    }

    fn runner_took_lock(&self, _: &str, _: &str) -> bool {
        false
    }
}

async fn core_full(
    dir: &TestDir,
    role_there: bool,
    gate: Option<Arc<Gate>>,
    runners: Arc<dyn session_app::Runners>,
) -> NewCore {
    core_making(dir, Arc::new(Fake(role_there)), gate, runners).await
}

async fn core_making(
    dir: &TestDir,
    making: Arc<dyn Making>,
    gate: Option<Arc<Gate>>,
    runners: Arc<dyn session_app::Runners>,
) -> NewCore {
    let next = std::sync::atomic::AtomicU8::new(1);
    let clock = worker_test_support::SharedClock::open(dir.path()).expect("a clock");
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
            making,
            clock: Arc::new(clock),
            moments: match gate {
                Some(gate) => gate,
                None => {
                    Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments"))
                }
            },
            files: Arc::new(worker_app::NoFiles),
            runner_wait: Duration::from_secs(30),
            held_retry: Backoff {
                initial: SignedDuration::from_millis(50),
                multiplier: 1.6,
                max: SignedDuration::from_millis(200),
                jitter: 0.0,
            },
        },
        runners,
    )
    .await
    .expect("the new core")
}

fn open() -> WorkerCall {
    open_in("/work".into())
}

fn open_in(directory: std::path::PathBuf) -> WorkerCall {
    WorkerCall::Open {
        role: "default".into(),
        title: "docs".into(),
        directory,
        may_miss: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_she_types_into_is_opened_and_the_same_call_is_the_same_worker() {
    let dir = TestDir::new("worker-door-open");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let first = keeper
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened");
    assert!(
        first.recorded.contains(&"WorkerOpened".to_owned()),
        "{first:?}"
    );
    let again = keeper
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened again");
    assert_eq!(first, again, "the same call, the same answer");
    let workers = core
        .views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == first.worker && w.role == "default")
        })
        .await
        .expect("the workers");
    assert_eq!(workers.len(), 1, "one worker, not two");
    assert_eq!(
        (workers[0].role.as_str(), workers[0].title.as_str()),
        ("default", "docs")
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resume_starts_her_worker_and_a_message_to_it_waits_until_one() {
    let dir = TestDir::new("worker-door-resume");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = keeper
        .call(CallId::from("call-1"), open_in(dir.path().to_path_buf()))
        .await
        .expect("opened")
        .worker;
    // A message to a person's own worker only waits: its agent needs her terminal.
    keeper
        .call(
            CallId::from("call-2"),
            WorkerCall::Send {
                worker: worker.clone(),
                text: "later".into(),
                way: String::new(),
            },
        )
        .await
        .expect("sent");
    let resting = core
        .views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.role == "default"))
        .await
        .expect("the workers");
    assert_eq!(
        resting[0].state, "resting",
        "it did not start for the message"
    );
    let resumed = keeper
        .call(
            CallId::from("call-3"),
            WorkerCall::Resume {
                worker: worker.clone(),
                may_miss: false,
            },
        )
        .await
        .expect("resumed");
    assert!(
        resumed.recorded.contains(&"WorkerResumed".to_owned()),
        "{resumed:?}"
    );
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "set up"))
        .await
        .expect("the workers");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_whole_with_its_code_and_what_to_do() {
    let dir = TestDir::new("worker-door-refused");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let Err(WorkerFailure::Refused(none)) = keeper
        .call(
            CallId::from("call-1"),
            WorkerCall::Send {
                worker: "nobody-here".into(),
                text: "hello".into(),
                way: String::new(),
            },
        )
        .await
    else {
        panic!("refused");
    };
    assert_eq!(none.code, "no-such-worker");
    assert!(
        none.advice.contains("ctxloom worker list"),
        "{}",
        none.advice
    );
    // Nothing to set aside where the record can be read.
    let worker = keeper
        .call(CallId::from("call-2"), open())
        .await
        .expect("opened")
        .worker;
    let Err(WorkerFailure::Refused(sound)) = keeper
        .call(
            CallId::from("call-3"),
            WorkerCall::SetStoreAside {
                worker: worker.clone(),
            },
        )
        .await
    else {
        panic!("refused");
    };
    assert_eq!(sound.code, "store-is-not-damaged");
    // A closed worker refuses every later command, this one too.
    keeper
        .call(
            CallId::from("call-4"),
            WorkerCall::Close {
                worker: worker.clone(),
                with_children: false,
            },
        )
        .await
        .expect("close asked");
    // The close is asked; the session ends, and then the worker is closed. The list says when.
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "closed"))
        .await
        .expect("the workers");
    let Err(WorkerFailure::Refused(closed)) = keeper
        .call(CallId::from("call-5"), WorkerCall::SetStoreAside { worker })
        .await
    else {
        panic!("refused");
    };
    assert_eq!(closed.code, "is-closed", "{closed:?}");
    core.shutdown(Duration::ZERO).await;
}

/// WORKER-MAIL-005: a message of more than 512 KiB is refused at once, before anything is recorded, with its size, the limit, and the word
/// to put the text into a file; one of exactly that size is taken, and how many wait for a worker has no limit.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_of_more_than_the_limit_is_refused_at_once_and_none_waits_for_the_worker() {
    let dir = TestDir::new("worker-door-too-large");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = keeper
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened")
        .worker;
    let Err(WorkerFailure::Refused(large)) = keeper
        .call(
            CallId::from("call-2"),
            WorkerCall::Send {
                worker: worker.clone(),
                text: "x".repeat(600 * 1024),
                way: String::new(),
            },
        )
        .await
    else {
        panic!("refused");
    };
    assert_eq!(large.code, "message-too-large");
    assert!(
        large.advice.contains("600 KiB")
            && large.advice.contains("512 KiB")
            && large.advice.contains("file"),
        "{}",
        large.advice
    );
    let owed = |core: &NewCore| {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: "worker".to_owned(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(
                worker_rules::worker_root(&worker),
            )),
            edition: None,
        };
        let app = core.app();
        async move {
            app.events(&cover)
                .await
                .unwrap_or_default()
                .iter()
                .filter_map(angzarr_embedded::angzarr_router::page_event)
                .filter_map(|any| worker_v2::domain::WorkerEvent::from_any(any).ok())
                .filter(|e| matches!(e, worker_v2::domain::WorkerEvent::MessageAccepted(_)))
                .count()
        }
    };
    let before = owed(&core).await;
    keeper
        .call(
            CallId::from("call-3"),
            WorkerCall::Send {
                worker: worker.clone(),
                text: "x".repeat(512 * 1024),
                way: String::new(),
            },
        )
        .await
        .expect("the most that one message may hold is taken");
    assert_eq!(owed(&core).await, before + 1, "the large one recorded none");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_that_is_not_there_is_refused_at_the_door_with_the_roles_that_are() {
    let dir = TestDir::new("worker-door-role");
    let core = core(&dir, false).await;
    let Err(WorkerFailure::Refused(r)) = core
        .worker_keeper()
        .call(CallId::from("call-1"), open())
        .await
    else {
        panic!("refused");
    };
    assert_eq!(r.code, "no-such-role");
    assert_eq!(r.names, ["developer"]);
    assert!(
        core.views().workers().await.expect("workers").is_empty(),
        "no worker was opened"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_no_worker_has_is_refused_by_every_command_and_makes_no_row() {
    let dir = TestDir::new("worker-door-nobody");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    for (n, what) in [
        WorkerCall::Stop {
            worker: "nobody-here".into(),
        },
        WorkerCall::Resume {
            worker: "nobody-here".into(),
            may_miss: false,
        },
        WorkerCall::Clear {
            worker: "nobody-here".into(),
        },
        WorkerCall::SetStoreAside {
            worker: "nobody-here".into(),
        },
        WorkerCall::Close {
            worker: "nobody-here".into(),
            with_children: false,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let Err(WorkerFailure::Refused(r)) =
            keeper.call(CallId::from(format!("call-{n}")), what).await
        else {
            panic!("refused");
        };
        assert_eq!(r.code, "no-such-worker", "{r:?}");
    }
    assert!(
        core.views().workers().await.expect("workers").is_empty(),
        "no row for a name that nobody has"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_of_the_person_wakes_a_child_that_has_no_worktree() {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use words_v2::domain::{Kind, Message, Urgency};
    use worker_v2::domain::{WorkerClient, WorkerRoot};
    let dir = TestDir::new("worker-door-wake");
    let core = core(&dir, true).await;
    // A child whose worktree is refused (the files of this test make none): it rests with no directory.
    WorkerClient::new(core.app())
        .open_worker(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            "brisk-copper-moth",
        ))))
        .name("brisk-copper-moth".to_owned())
        .kind(Kind::Child)
        .role("default".to_owned())
        .orchestrator("amber-quiet-heron".to_owned())
        .orchestrator_in_container(false)
        .project("/work".to_owned())
        .title(String::new())
        .message(Message {
            id: "m1".into(),
            text: "first".into(),
            urgency: Urgency::Wake,
            from: "amber-quiet-heron".into(),
            accepted: angzarr_embedded::Timestamp::constant(1, 0),
            may_wake: true,
            place: 0,
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(
            angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16]))
                .within(Duration::from_secs(10)),
        )
        .await
        .expect("opened");
    // The list says when the worktree was refused: only then is the child without one.
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.state == "no worktree"))
        .await
        .expect("the workers");
    // Her message wakes it: its worktree is wanted again, which only a waking message or a resume does.
    let sent = core
        .worker_keeper()
        .call(
            CallId::from("call-9"),
            WorkerCall::Send {
                worker: "brisk-copper-moth".into(),
                text: "come back".into(),
                way: String::new(),
            },
        )
        .await
        .expect("sent");
    assert!(
        sent.recorded.contains(&"WorktreeWanted".to_owned()),
        "{sent:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

/// A reading of roles that the test turns off: the role was there when the worker was opened, and is gone when the call is repeated.
struct Goes(std::sync::atomic::AtomicBool);

impl session_app::Making for Goes {
    fn admit(
        &self,
        wanted: &session::domain::StartWanted,
    ) -> Result<session_app::Admission, session_app::Refused> {
        if self.0.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(session_app::Refused::Role {
                detail: "no-such-role".into(),
                roles: vec!["developer".into()],
            });
        }
        Fake(true).admit(wanted)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_repeated_after_the_role_is_gone_gets_the_answer_it_got() {
    let dir = TestDir::new("worker-door-repeat");
    let goes = Arc::new(Goes(std::sync::atomic::AtomicBool::new(false)));
    let next = std::sync::atomic::AtomicU8::new(1);
    let core = NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: dir.path().join("session-doors"),
        fs: fs(),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: goes.clone(),
        clock: Arc::new(worker_test_support::SharedClock::open(dir.path()).expect("a clock")),
        moments: Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments")),
        files: Arc::new(worker_app::NoFiles),
        runner_wait: Duration::from_secs(30),
        held_retry: Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        },
    })
    .await
    .expect("the new core");
    let keeper = core.worker_keeper();
    let first = keeper
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened");
    goes.0.store(true, std::sync::atomic::Ordering::SeqCst);
    let again = keeper.call(CallId::from("call-1"), open()).await;
    assert_eq!(
        again,
        Ok(first),
        "a call that is known is answered from the worker, before the role is judged"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_shows_the_directory_a_worker_works_in() {
    let dir = TestDir::new("worker-door-directory");
    let core = core(&dir, true).await;
    let worker = core
        .worker_keeper()
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened")
        .worker;
    let rows = core
        .views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == worker && w.directory == "/work")
        })
        .await
        .expect("the workers");
    assert!(rows.iter().any(|w| w.directory == "/work"));
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_is_repeated_after_the_end_gets_the_answer_it_got() {
    let dir = TestDir::new("worker-door-close-repeat");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = keeper
        .call(CallId::from("call-1"), open())
        .await
        .expect("opened")
        .worker;
    let close = || WorkerCall::Close {
        worker: worker.clone(),
        with_children: false,
    };
    let first = keeper.call(CallId::from("call-2"), close()).await;
    assert!(first.is_ok(), "{first:?}");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "closed"))
        .await
        .expect("the workers");
    // The same call comes again, after the end: it is the same answer, and not a refusal of a closed worker.
    assert_eq!(keeper.call(CallId::from("call-2"), close()).await, first);
    // Another call is another close, and is refused as closed.
    let Err(WorkerFailure::Refused(other)) = keeper.call(CallId::from("call-3"), close()).await
    else {
        panic!("refused");
    };
    assert_eq!(other.code, "is-closed");
    core.shutdown(Duration::ZERO).await;
}

fn resume(worker: &str) -> WorkerCall {
    WorkerCall::Resume {
        worker: worker.to_owned(),
        may_miss: false,
    }
}

fn refused_code(failure: &WorkerFailure) -> String {
    match failure {
        WorkerFailure::Refused(r) => r.code.clone(),
        other => format!("{other:?}"),
    }
}

fn refused_worker(failure: &WorkerFailure) -> String {
    match failure {
        WorkerFailure::Refused(r) => r.worker.clone(),
        other => format!("{other:?}"),
    }
}

async fn opened(
    keeper: &Arc<dyn worker_ports::WorkerKeeper>,
    views: &session_views::Views,
    dir: &TestDir,
) -> String {
    let worker = keeper
        .call(CallId::from("open"), open_in(dir.path().to_path_buf()))
        .await
        .expect("opened")
        .worker;
    // The list that the door reads to tell her own worker is a projection: it is waited for.
    views
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.kind == "Own"))
        .await
        .expect("the workers");
    worker
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_start_is_made_answers_the_waiting_command_that_it_was_stopped_before_it_started(
) {
    let dir = TestDir::new("worker-door-stop-making");
    let gate = Gate::at("new-core-making");
    let core = core_with(&dir, true, Some(gate.clone())).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("resume"), resume(&worker)).await }
    });
    gate.arrived(1).await;
    keeper
        .call(
            CallId::from("stop"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect("stopped");
    gate.open();
    let answer = tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("the command is answered, not left waiting")
        .expect("joined");
    assert_eq!(
        refused_code(&answer.expect_err("a start that was voided")),
        "stopped-before-started"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_while_the_start_is_made_answers_the_waiting_command_that_the_worker_is_closed() {
    let dir = TestDir::new("worker-door-close-making");
    let gate = Gate::at("new-core-making");
    let core = core_with(&dir, true, Some(gate.clone())).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("resume"), resume(&worker)).await }
    });
    gate.arrived(1).await;
    keeper
        .call(
            CallId::from("close"),
            WorkerCall::Close {
                worker: worker.clone(),
                with_children: false,
            },
        )
        .await
        .expect("closed");
    gate.open();
    let answer = tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("the command is answered, not left waiting")
        .expect("joined");
    assert_eq!(
        refused_code(&answer.expect_err("a start that was voided")),
        "is-closed"
    );
    core.shutdown(Duration::ZERO).await;
}

/// The daemon killed after the start was wanted and before it answered: the gate never opens in the first core. The command repeats its
/// call under the same id to the next one, and gets its own start, not "in use".
async fn a_repeat_after_a_killed_daemon_finds_its_own_start(
    first: WorkerCall,
    second: WorkerCall,
    name: &str,
) {
    let dir = TestDir::new(name);
    let gate = Gate::at("new-core-making");
    let before = core_with(&dir, true, Some(gate.clone())).await;
    let keeper = before.worker_keeper();
    let worker = if matches!(first, WorkerCall::Run { .. }) {
        String::new()
    } else {
        opened(&keeper, &before.views(), &dir).await
    };
    // The directory of a run exists: a resume is refused where the worker's directory is gone, and whether the call meets that depends on
    // whether the list has caught up with the opening, which a test does not wait for.
    let first = match first {
        WorkerCall::Resume { .. } => resume(&worker),
        WorkerCall::Run {
            role,
            title,
            may_miss,
            ..
        } => WorkerCall::Run {
            directory: dir.path().to_path_buf(),
            role,
            title,
            may_miss,
        },
        other => other,
    };
    let waiting = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.call(CallId::from("the-call"), first).await }
    });
    gate.arrived(1).await;
    waiting.abort();
    before.shutdown(Duration::ZERO).await;
    let after = core(&dir, true).await;
    let keeper = after.worker_keeper();
    let second = match second {
        WorkerCall::Resume { .. } => resume(&worker),
        WorkerCall::Run {
            role,
            title,
            may_miss,
            ..
        } => WorkerCall::Run {
            directory: dir.path().to_path_buf(),
            role,
            title,
            may_miss,
        },
        other => other,
    };
    let began = std::time::Instant::now();
    let done = tokio::time::timeout(
        Duration::from_secs(15),
        keeper.call(CallId::from("the-call"), second),
    )
    .await
    .expect("the repeat is answered")
    .expect("its own start");
    assert!(done.run.is_some(), "{done:?}");
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "it did not wait for a start that is not its own"
    );
    after.shutdown(Duration::ZERO).await;
    gate.open();
}

fn run_call(dir: &str) -> WorkerCall {
    WorkerCall::Run {
        role: "default".into(),
        title: "docs".into(),
        directory: dir.into(),
        may_miss: false,
    }
}

/// The order that a run whose directory is not there raced with: the list has the worker when the resume is made, and the resume is
/// refused at once, whatever the call is. A run that is meant to start therefore works in a directory that is there.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_is_refused_directory_gone_once_the_list_has_the_worker_whose_directory_is_not_there(
) {
    let dir = TestDir::new("worker-door-directory-gone");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let there = dir.path().join("there");
    fs().create_dir_all(&there, os::Mode::from_bits(0o755))
        .expect("a directory");
    let worker = keeper
        .call(CallId::from("open"), open_in(there.clone()))
        .await
        .expect("opened")
        .worker;
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.kind == "Own"))
        .await
        .expect("the workers");
    fs().remove_dir(&there).expect("the directory is removed");
    let refused = keeper
        .call(CallId::from("resume"), resume(&worker))
        .await
        .expect_err("a directory that is gone");
    assert_eq!(refused_code(&refused), "directory-gone");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resume_that_is_repeated_after_a_killed_daemon_finds_its_own_start() {
    a_repeat_after_a_killed_daemon_finds_its_own_start(
        resume(""),
        resume(""),
        "worker-door-killed-resume",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_is_repeated_after_a_killed_daemon_finds_its_own_start() {
    a_repeat_after_a_killed_daemon_finds_its_own_start(
        run_call("/work"),
        run_call("/work"),
        "worker-door-killed-run",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn of_two_resumes_held_at_the_door_before_either_is_sent_one_starts_and_the_other_is_told_it_is_in_use(
) {
    let dir = TestDir::new("worker-door-two-resumes");
    let gate = Gate::at("door-before-resume");
    let core = core_with(&dir, true, Some(gate.clone())).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let calls: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|id| {
            let (keeper, worker) = (keeper.clone(), worker.clone());
            tokio::spawn(async move { keeper.call(CallId::from(id), resume(&worker)).await })
        })
        .collect();
    gate.arrived(2).await;
    gate.open();
    let mut answers = Vec::new();
    for call in calls {
        answers.push(
            tokio::time::timeout(Duration::from_secs(25), call)
                .await
                .expect("answered")
                .expect("joined"),
        );
    }
    let started: Vec<_> = answers
        .iter()
        .filter(|a| a.as_ref().is_ok_and(|d| d.run.is_some()))
        .collect();
    assert_eq!(started.len(), 1, "{answers:?}");
    let refused: Vec<String> = answers
        .iter()
        .filter_map(|a| a.as_ref().err().map(refused_code))
        .collect();
    assert_eq!(refused, ["worker-in-use"], "{answers:?}");
    core.shutdown(Duration::ZERO).await;
}

/// Whether the session `session` has recorded that its runner is gone.
async fn lost(core: &NewCore, session: &str) -> bool {
    session_events(core, session)
        .await
        .iter()
        .any(|e| matches!(e, session::domain::SessionEvent::RunnerLost(_)))
}

/// Moves the test home's clock on, which the lock watch's grace is waited on.
fn move_on(dir: &TestDir, by: Duration) {
    worker_test_support::SharedClock::open(dir.path())
        .expect("a clock")
        .advance(by)
        .expect("the clock moves");
}

/// Until the lock watch waits out the grace of a start that it found: a sleeper of the test home's clock is due that long from now.
async fn grace_is_waited(dir: &TestDir) {
    use worker_ports::Clock as _;
    let clock = worker_test_support::SharedClock::open(dir.path()).expect("a clock");
    let due = clock
        .now()
        .checked_add(daemon_node::START_GRACE)
        .expect("a time");
    while !clock.dues().contains(&due) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A start that was made, whose call died with the daemon, and whose runner took no lock: the next daemon gives it the grace and then
/// records that its runner is gone, as for a runner that never came.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_no_runner_claimed_when_the_daemon_began_again_is_over_after_the_grace() {
    let dir = TestDir::new("worker-door-unclaimed");
    let before = core(&dir, true).await;
    let keeper = before.worker_keeper();
    let worker = opened(&keeper, &before.views(), &dir).await;
    let started = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started");
    let session = started.run.expect("a run").session;
    before.shutdown(Duration::ZERO).await;
    let after = core_full(&dir, true, None, Arc::new(NoLock)).await;
    // The grace is waited for on ctxloom's clock: the test moves it when the watch waits, and then waits for the loss, with a backstop.
    grace_is_waited(&dir).await;
    move_on(&dir, daemon_node::START_GRACE + Duration::from_secs(1));
    for _ in 0..100 {
        if lost(&after, &session).await {
            after.shutdown(Duration::ZERO).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("a start that nobody claimed stayed starting");
}

/// The grace is for the runs that were starting when the daemon began, taken once, before any waiting. A start that comes to a daemon
/// that has been up for hours is not one of them, however slowly its runner takes the lock.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_made_after_the_daemon_began_is_not_judged_by_the_grace() {
    let dir = TestDir::new("worker-door-late-start");
    let core = core_full(&dir, true, None, Arc::new(NoLock)).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let started = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started");
    let session = started.run.expect("a run").session;
    move_on(&dir, daemon_node::START_GRACE + Duration::from_secs(1));
    // What the grace would have done at once, on the real clock of the old watch, is given more than its two seconds to happen.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(
        !lost(&core, &session).await,
        "a start that came after the daemon began was declared lost"
    );
    core.shutdown(Duration::ZERO).await;
}

/// The grace of a start that was found when the daemon began ends when the command's repeated call has come back: the call that is
/// kept open says by itself if its command goes, and the watch does not judge the start before.
#[tokio::test(flavor = "multi_thread")]
async fn the_grace_of_a_found_start_ends_when_the_repeated_call_has_come_back() {
    let dir = TestDir::new("worker-door-grace-ends");
    let before = core(&dir, true).await;
    let keeper = before.worker_keeper();
    let worker = opened(&keeper, &before.views(), &dir).await;
    keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started");
    before.shutdown(Duration::ZERO).await;
    let after = core_full(&dir, true, None, Arc::new(NoLock)).await;
    grace_is_waited(&dir).await;
    let keeper = after.worker_keeper();
    let again = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("its own start");
    let place = again.run.expect("a run");
    let session = place.session.clone();
    let holding = tokio::spawn({
        let keeper = keeper.clone();
        async move {
            keeper
                .keep_start(place, Box::pin(futures::future::pending()))
                .await;
        }
    });
    move_on(&dir, daemon_node::START_GRACE + Duration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(
        !lost(&after, &session).await,
        "a start whose command had come back was declared lost by the grace"
    );
    holding.abort();
    after.shutdown(Duration::ZERO).await;
}

/// A start of her own whose run is over (its runner was found gone) is never answered as if it ran: the command that repeats its call
/// is given a start of its own that is made anew, once the run is settled.
#[tokio::test(flavor = "multi_thread")]
async fn a_repeat_that_finds_its_own_start_over_is_given_a_new_run_and_not_the_dead_one() {
    let dir = TestDir::new("worker-door-own-over");
    let before = core(&dir, true).await;
    let keeper = before.worker_keeper();
    let worker = opened(&keeper, &before.views(), &dir).await;
    let first = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    before.shutdown(Duration::ZERO).await;
    let after = core_full(&dir, true, None, Arc::new(NoLock)).await;
    grace_is_waited(&dir).await;
    move_on(&dir, daemon_node::START_GRACE + Duration::from_secs(1));
    while !lost(&after, &first.session).await {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let keeper = after.worker_keeper();
    let repeating = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("the-call"), resume(&worker)).await }
    });
    // Her command waits for the settling, as for any run that is being ended; the settling ends the run.
    recorded(&after, &first.session, |e| {
        matches!(e, session::domain::SessionEvent::StartAwaited(_))
    })
    .await;
    record_settled(&after, &first.session, &first.run).await;
    let second = tokio::time::timeout(Duration::from_secs(20), repeating)
        .await
        .expect("answered")
        .expect("joined")
        .expect("a start")
        .run
        .expect("a run");
    assert_ne!(
        second.run, first.run,
        "the dead run was answered as if it ran"
    );
    after.shutdown(Duration::ZERO).await;
}

/// What the settling runner tells when it has settled `run`: it ended, the runner was lost.
async fn record_settled(core: &NewCore, session: &str, run: &str) {
    record_settled_with(core, session, run, false).await;
}

/// The same, with the end telling that the run's store could not be read.
async fn record_settled_with(core: &NewCore, session: &str, run: &str, damaged: bool) {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use session::domain::{SessionClient, SessionRoot};
    SessionClient::new(core.app())
        .record_run_ended(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(session),
        )))
        .run(run.to_owned())
        .how(words_v2::domain::Ending::RunnerLost)
        .code(0)
        .signal(0)
        .goes_on_as(String::new())
        .store_damaged(damaged)
        .unreadable(if damaged {
            "run.db".to_owned()
        } else {
            String::new()
        })
        .problem(String::new())
        .limit_until(angzarr_embedded::Timestamp::UNIX_EPOCH)
        .differs(Vec::new())
        .left(false)
        .turn_completed(false)
        .turn_cut(false)
        .when(angzarr_embedded::Timestamp::UNIX_EPOCH)
        .send_with(
            angzarr_embedded::SendOptions::new(format!("{run}/settled").as_str())
                .within(Duration::from_secs(10)),
        )
        .await
        .expect("settled");
}

/// A resume that has to wait until the run before is cleaned up says so before it waits, not with its answer: the call that is told where
/// to speak says it at once, while the start is still being waited for.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_that_waits_for_the_run_before_says_so_before_it_waits() {
    let dir = TestDir::new("worker-door-says-first");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started");
    // A stop of a run that no runner ever began: the session holds a run that is being ended, and nothing records its end.
    keeper
        .call(
            CallId::from("stop"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect("stop asked");
    let (say, mut heard) = futures::channel::mpsc::unbounded::<String>();
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move {
            keeper
                .call_saying(CallId::from("second"), resume(&worker), say)
                .await
        }
    });
    let note = tokio::time::timeout(Duration::from_secs(5), futures::StreamExt::next(&mut heard))
        .await
        .expect("it speaks before it has its answer")
        .expect("a note");
    assert!(note.contains("being cleaned up"), "{note}");
    assert!(!waiting.is_finished(), "the start still waits");
    waiting.abort();
    core.shutdown(Duration::ZERO).await;
}

/// The time that a stop gives its run is the setting `stop.wait` as it is when the stop is asked, and not a time of the door's own.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_gives_its_run_the_time_that_the_setting_says() {
    let dir = TestDir::new("worker-door-stop-wait");
    let wait = Arc::new(std::sync::Mutex::new(Duration::from_secs(3)));
    let core = core(&dir, true).await.stopping_within({
        let wait = Arc::clone(&wait);
        Arc::new(move || *wait.lock().unwrap())
    });
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started");
    // The time of the stop is the clock that ctxloom reads, which stands still here: the moment it was asked at is that clock's, and not
    // the machine's, which runs on while the test sets itself up (a slow machine then gave the run less than two seconds).
    let asked_at = {
        use worker_ports::Clock as _;
        worker_test_support::SharedClock::open(dir.path())
            .expect("the clock of the home")
            .now()
            .since_epoch()
    };
    keeper
        .call(
            CallId::from("stop"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect("stop asked");
    let until = session_events(&core, &format!("{worker}.1"))
        .await
        .into_iter()
        .find_map(|e| match e {
            session::domain::SessionEvent::StopAsked(a) => Some(a.until),
            _ => None,
        })
        .expect("the stop is on record with its time");
    let given = Duration::from_millis(u64::try_from(until.as_millisecond()).unwrap_or(0))
        .checked_sub(asked_at)
        .expect("the time is after the ask");
    assert!(
        given > Duration::from_secs(2) && given <= Duration::from_secs(4),
        "the run is given about 3 seconds, not the fixed ten: {given:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

/// What the session `session` has recorded.
async fn session_events(core: &NewCore, session: &str) -> Vec<session::domain::SessionEvent> {
    use angzarr_embedded::v1::{Cover, Uuid};
    use angzarr_embedded::Payload as _;
    let cover = Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(session))),
        edition: None,
    };
    core.app()
        .events(&cover)
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| session::domain::SessionEvent::from_any(any).ok())
        .collect()
}

/// Until the session has recorded what `is` says: the hold that the test then acts in, never a wait for a time.
async fn recorded(
    core: &NewCore,
    session: &str,
    is: impl Fn(&session::domain::SessionEvent) -> bool,
) {
    while !session_events(core, session).await.iter().any(&is) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A resume that came while the run before was being ended is awaited by the session; what ends the run for good (a stop, a close) before
/// that start is made leaves the command with an answer, not waiting for a start that no longer comes.
async fn an_awaited_start_that_the_session_drops_answers_the_command(
    name: &str,
    then: impl FnOnce(String) -> WorkerCall,
    code: &str,
) {
    use session::domain::SessionEvent;
    let dir = TestDir::new(name);
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started");
    let session = format!("{worker}.1");
    let stopping = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move {
            keeper
                .call(CallId::from("stop-first"), WorkerCall::Stop { worker })
                .await
        }
    });
    recorded(&core, &session, |e| matches!(e, SessionEvent::StopAsked(_))).await;
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("second"), resume(&worker)).await }
    });
    recorded(&core, &session, |e| {
        matches!(e, SessionEvent::StartAwaited(_))
    })
    .await;
    let ending = tokio::spawn({
        let keeper = keeper.clone();
        let call = then(worker.clone());
        async move { keeper.call(CallId::from("then"), call).await }
    });
    let answer = tokio::time::timeout(Duration::from_secs(10), waiting)
        .await
        .expect("the command is answered, not left waiting for a start that does not come")
        .expect("joined");
    assert_eq!(
        refused_code(&answer.expect_err("a start that the session dropped")),
        code
    );
    stopping.abort();
    ending.abort();
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_crosses_a_resume_awaiting_the_run_before_answers_it_that_it_was_stopped() {
    an_awaited_start_that_the_session_drops_answers_the_command(
        "worker-door-awaited-stop",
        |worker| WorkerCall::Stop { worker },
        "stopped-before-started",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_crosses_a_resume_awaiting_the_run_before_is_refused_with_a_code_and_not_left_waiting(
) {
    an_awaited_start_that_the_session_drops_answers_the_command(
        "worker-door-awaited-close",
        |worker| WorkerCall::Close {
            worker,
            with_children: false,
        },
        "is-closed",
    )
    .await;
}

/// A maker for a program at a person's terminal: it has no time to have started (0), and what reads the library can be held back a moment.
struct AtATerminal {
    held: std::sync::atomic::AtomicBool,
}

impl Making for AtATerminal {
    fn admit(&self, start: &session::domain::StartWanted) -> Result<Admission, Refused> {
        while self.held.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut admitted = Fake(true).admit(start)?;
        admitted.waits.start = 0;
        Ok(admitted)
    }
}

/// The second start of a worker whose program has no time to start is born with a time to be made: the maker, held back a moment, is
/// not raced by the alarm of its own making, which would refuse the start before it was made.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_start_of_a_program_with_no_start_time_is_not_refused_while_the_maker_is_held_back(
) {
    use session::domain::SessionEvent;
    let dir = TestDir::new("worker-door-second-start");
    let making = Arc::new(AtATerminal {
        held: std::sync::atomic::AtomicBool::new(false),
    });
    let core = core_making(&dir, making.clone(), None, Arc::new(session_app::NoRunners)).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let first = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    let stopping = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move {
            keeper
                .call(CallId::from("stop"), WorkerCall::Stop { worker })
                .await
        }
    });
    recorded(&core, &first.session, |e| {
        matches!(e, SessionEvent::StopAsked(_))
    })
    .await;
    record_settled(&core, &first.session, &first.run).await;
    let _ = stopping.await;
    making.held.store(true, std::sync::atomic::Ordering::SeqCst);
    let second = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("second"), resume(&worker)).await }
    });
    let wanted =
        |e: &SessionEvent| matches!(e, SessionEvent::StartWanted(w) if w.run.ends_with(".2"));
    recorded(&core, &first.session, wanted).await;
    // The alarm of the making, if it was born over, fires as soon as the clock is past now, which it is after a few seconds.
    move_on(&dir, Duration::from_secs(100));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let refused = session_events(&core, &first.session)
        .await
        .iter()
        .any(|e| matches!(e, SessionEvent::StartRefused(_)));
    making
        .held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(!refused, "the start was refused while it was being made");
    let done = tokio::time::timeout(Duration::from_secs(10), second)
        .await
        .expect("answered")
        .expect("joined")
        .expect("a start");
    assert!(done.run.is_some(), "{done:?}");
    core.shutdown(Duration::ZERO).await;
}

/// What the worker has recorded.
async fn worker_events(core: &NewCore, worker: &str) -> Vec<worker_v2::domain::WorkerEvent> {
    use angzarr_embedded::v1::{Cover, Uuid};
    use angzarr_embedded::Payload as _;
    let cover = Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::worker_root(worker))),
        edition: None,
    };
    core.app()
        .events(&cover)
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| worker_v2::domain::WorkerEvent::from_any(any).ok())
        .collect()
}

/// A close that waits for the run that is ending is told by the list while it waits: the worker is closing, not idle or starting.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_says_closing_for_a_worker_whose_close_waits_for_its_run() {
    let dir = TestDir::new("worker-door-closing");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started");
    let closing = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move {
            keeper
                .call(
                    CallId::from("close"),
                    WorkerCall::Close {
                        worker,
                        with_children: false,
                    },
                )
                .await
        }
    });
    while !worker_events(&core, &worker)
        .await
        .iter()
        .any(|e| matches!(e, worker_v2::domain::WorkerEvent::CloseAsked(_)))
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The list is a projection: it is waited for to show what is on record.
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let lines = keeper
                .call(CallId::from("list"), WorkerCall::List)
                .await
                .expect("the list")
                .lines;
            let state = lines
                .iter()
                .find(|l| l.name == worker)
                .map(|l| l.state.clone())
                .unwrap_or_default();
            if state == "closing" {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    closing.abort();
    assert!(seen.is_ok(), "the list does not say that it closes");
    core.shutdown(Duration::ZERO).await;
}

/// A resume that crosses with another's start that waits for the run before (whose runner is gone and settling) is told at once that the
/// worker is in use by that start: it does not wait the time that a lost start is given while the other terminal's start waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_that_crosses_with_a_start_that_waits_for_the_run_before_is_told_at_once_that_the_worker_is_in_use(
) {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use session::domain::{SessionClient, SessionEvent, SessionRoot};
    let dir = TestDir::new("worker-door-cross-awaited");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let first = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    let root = || SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(&first.session)));
    SessionClient::new(core.app())
        .record_runner_gone(root())
        .run(first.run.clone())
        .send_with(angzarr_embedded::SendOptions::new("gone").within(Duration::from_secs(10)))
        .await
        .expect("lost");
    let second = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("second"), resume(&worker)).await }
    });
    recorded(&core, &first.session, |e| {
        matches!(e, SessionEvent::StartAwaited(_))
    })
    .await;
    let told = tokio::time::timeout(
        Duration::from_secs(5),
        keeper.call(CallId::from("third"), resume(&worker)),
    )
    .await
    .expect("the third resume is told at once, not after the time that a lost start is given")
    .expect_err("a refusal");
    let worker_ports::WorkerFailure::Refused(told) = told else {
        panic!("a refusal: {told:?}");
    };
    assert_eq!(told.code, "worker-in-use");
    second.abort();
    core.shutdown(Duration::ZERO).await;
}

/// A resume that waits for the run before, which its session cannot settle (the old agent runs where ctxloom cannot end it), is answered
/// when the session gives up: where the old agent still runs. It asks the session once, not again for as long as it lives.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_whose_session_gives_up_for_an_old_agent_is_told_where_it_runs_and_asks_once() {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use session::domain::{SessionClient, SessionEvent, SessionRoot};
    let dir = TestDir::new("worker-door-given-up");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let first = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    let root = || SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(&first.session)));
    // The runner of the run is lost, and its settling has not ended.
    SessionClient::new(core.app())
        .record_runner_gone(root())
        .run(first.run.clone())
        .send_with(angzarr_embedded::SendOptions::new("gone").within(Duration::from_secs(10)))
        .await
        .expect("lost");
    let second = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("second"), resume(&worker)).await }
    });
    recorded(&core, &first.session, |e| {
        matches!(e, SessionEvent::StartAwaited(_))
    })
    .await;
    SessionClient::new(core.app())
        .record_not_settled(root())
        .run(first.run.clone())
        .r#where("process 4242 on this machine".to_owned())
        .send_with(
            angzarr_embedded::SendOptions::new("not-settled").within(Duration::from_secs(10)),
        )
        .await
        .expect("told");
    let told = tokio::time::timeout(Duration::from_secs(8), second)
        .await
        .expect("her command is answered when the session gives up, and does not wait for ever")
        .expect("joined")
        .expect_err("a refusal");
    let worker_ports::WorkerFailure::Refused(told) = told else {
        panic!("a refusal: {told:?}");
    };
    assert_eq!(told.code, "old-agent-runs");
    assert!(told.detail.contains("4242"), "{}", told.detail);
    let asked = session_events(&core, &first.session)
        .await
        .iter()
        .filter(|e| matches!(e, SessionEvent::StartAwaited(_)))
        .count();
    assert_eq!(asked, 1, "it asked the session again");
    core.shutdown(Duration::ZERO).await;
}

/// A call that breaks while its command lives says nothing of the run when the command has repeated it and that call is open: the
/// start is the repeat's, and recording it as never come would end what the repeat has.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_breaks_is_silent_while_a_call_of_the_same_run_is_open() {
    let dir = TestDir::new("worker-door-broken-call");
    let core = core_full(&dir, true, None, Arc::new(NoLock)).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let place = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    // Both calls are made (the second is the command's repeat) before the first breaks.
    let repeat = keeper.keep_start(place.clone(), Box::pin(futures::future::pending()));
    let broken = keeper.keep_start(place.clone(), Box::pin(futures::future::ready(())));
    broken.await;
    assert!(
        !lost(&core, &place.session).await,
        "the broken call recorded the start as never come while the repeat was open"
    );
    // When the last call breaks, the start is over.
    drop(repeat);
    let last = keeper.keep_start(place.clone(), Box::pin(futures::future::ready(())));
    last.await;
    assert!(
        lost(&core, &place.session).await,
        "the last call said nothing"
    );
    core.shutdown(Duration::ZERO).await;
}

/// A resume that crosses with a start whose command is still there (its call is open, the runner has not yet taken the lock) is told
/// that the worker is in use at once: the lock is free because the runner has not begun, not because it is gone, and the person does
/// not look at an empty terminal for the time that a lost start is given.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_that_crosses_with_a_start_whose_command_is_there_is_told_at_once_that_the_worker_is_in_use(
) {
    let dir = TestDir::new("worker-door-cross-open");
    let core = core_full(&dir, true, None, Arc::new(FreeLock)).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let place = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    // The command of the first start is there: its call is open, and the lock is not taken.
    let start = keeper.keep_start(place, Box::pin(futures::future::pending()));
    let holding = tokio::spawn(start);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let told = tokio::time::timeout(
        Duration::from_secs(5),
        keeper.call(CallId::from("second"), resume(&worker)),
    )
    .await
    .expect("the second resume is told at once, not after the time that a lost start is given")
    .expect_err("a refusal");
    let worker_ports::WorkerFailure::Refused(told) = told else {
        panic!("a refusal: {told:?}");
    };
    assert_eq!(told.code, "worker-in-use");
    holding.abort();
    core.shutdown(Duration::ZERO).await;
}

/// A host whose runner record names the run, and whose lock is free: the record of a start that never began (a hook wrote it early),
/// until the host is told to forget it.
struct StaleRecord(std::sync::atomic::AtomicBool);

impl session_app::Runners for StaleRecord {
    fn start(
        &self,
        _: &session_app::RunnerStart,
        _: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        Ok(())
    }

    fn end(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }

    fn lock_is_free(&self, _: &str) -> bool {
        true
    }

    fn runner_took_lock(&self, _: &str, _: &str) -> bool {
        !self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn forget_stale_record(&self, _: &str, _: &str) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn wait_until_free(&self, _: &str) -> bool {
        true
    }
}

/// A record that says "the runner of this run holds the lock", found when a start of the run is made and answered, was written early and
/// stayed: it is taken away, and is not a runner that was lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_record_of_a_lock_that_is_free_is_not_a_runner_that_was_lost_for_a_start_that_has_not_begun(
) {
    let dir = TestDir::new("worker-door-stale-record");
    let core = core_full(
        &dir,
        true,
        None,
        Arc::new(StaleRecord(std::sync::atomic::AtomicBool::new(false))),
    )
    .await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let place = keeper
        .call(CallId::from("the-call"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        !lost(&core, &place.session).await,
        "a stale record made a start that has not begun a lost runner"
    );
    core.shutdown(Duration::ZERO).await;
}

/// A resume that the session awaits while the settling runner finds the record spoilt is answered that the store is damaged: the run's
/// end names no start, and the command is not left waiting for one.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_awaited_while_the_settling_runner_finds_the_store_damaged_is_told_so() {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use session::domain::{SessionClient, SessionEvent, SessionRoot};
    let dir = TestDir::new("worker-door-awaited-damaged");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let first = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    SessionClient::new(core.app())
        .record_runner_gone(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(&first.session),
        )))
        .run(first.run.clone())
        .send_with(angzarr_embedded::SendOptions::new("gone").within(Duration::from_secs(10)))
        .await
        .expect("lost");
    let second = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), worker.clone());
        async move { keeper.call(CallId::from("second"), resume(&worker)).await }
    });
    recorded(&core, &first.session, |e| {
        matches!(e, SessionEvent::StartAwaited(_))
    })
    .await;
    // The settling runner is held until here: it reports the end, and the record it could not read.
    record_settled_with(&core, &first.session, &first.run, true).await;
    let told = tokio::time::timeout(Duration::from_secs(8), second)
        .await
        .expect("her command is answered, not left waiting for a start that does not come")
        .expect("joined")
        .expect_err("a refusal");
    assert_eq!(refused_code(&told), "store-is-damaged");
    core.shutdown(Duration::ZERO).await;
}

/// A resume that comes after the session has recorded the end of a run whose store cannot be read, and before the worker has heard of it
/// (the policy that tells it is held at its moment), is answered at once that the store is damaged: the session refuses the start by
/// its own record, and the door says so without waiting for the worker. Nothing is started, and a second resume is told the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_before_the_worker_has_heard_of_the_damage_is_told_so_by_the_session_and_starts_nothing(
) {
    use session::domain::SessionEvent;
    let dir = TestDir::new("worker-door-damage-unheard");
    let gate = Gate::at("session-told-worker-damage");
    let core = core_with(&dir, true, Some(gate.clone())).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    let first = keeper
        .call(CallId::from("first"), resume(&worker))
        .await
        .expect("started")
        .run
        .expect("a run");
    record_settled_with(&core, &first.session, &first.run, true).await;
    gate.arrived(1).await;
    for call in ["second", "third"] {
        let told = tokio::time::timeout(
            Duration::from_secs(8),
            keeper.call(CallId::from(call), resume(&worker)),
        )
        .await
        .expect(
            "her command is answered by the session's refusal, and does not wait for the worker",
        )
        .expect_err("a refusal");
        assert_eq!(refused_code(&told), "store-is-damaged", "{call}");
    }
    let starts = session_events(&core, &first.session)
        .await
        .iter()
        .filter(|e| matches!(e, SessionEvent::StartWanted(w) if !w.again))
        .count();
    assert_eq!(
        starts, 1,
        "no start beside the run whose store cannot be read"
    );
    gate.open();
    core.shutdown(Duration::ZERO).await;
}

/// A worker whose record cannot be read is listed as damaged also after a stop of it: the stop does not mend the record, and only
/// setting it aside does.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_says_damaged_for_a_damaged_worker_after_it_is_stopped() {
    use angzarr_embedded::markup::AggregateRoot as _;
    use angzarr_embedded::v1::Uuid;
    use worker_v2::domain::{WorkerClient, WorkerRoot};
    let dir = TestDir::new("worker-door-damaged-stopped");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    WorkerClient::new(core.app())
        .record_store_damaged(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            &worker,
        ))))
        .run(format!("{worker}.1.1"))
        .unreadable("run.db".to_owned())
        .problem(String::new())
        .send_with(angzarr_embedded::SendOptions::new("damaged").within(Duration::from_secs(10)))
        .await
        .expect("recorded");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "damaged"))
        .await
        .expect("damaged");
    keeper
        .call(
            CallId::from("stop"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect("stopped");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "stopped"))
        .await
        .expect("the stop is on the list");
    let lines = keeper
        .call(CallId::from("list"), WorkerCall::List)
        .await
        .expect("the list")
        .lines;
    let state = lines
        .iter()
        .find(|l| l.name == worker)
        .map(|l| l.state.as_str());
    assert_eq!(state, Some("damaged"));
    core.shutdown(Duration::ZERO).await;
}

/// Spoils one page of a stream in the daemon's own store: its event is of a kind that nothing reads, as a page of a later or a damaged
/// build is. The page is otherwise whole.
async fn spoil_page(dir: &TestDir, domain: &str, root: [u8; 16], sequence: i64) {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, Row as _, SqlitePool};
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new().filename(dir.path().join("sessions.db")),
    )
    .await
    .expect("the store");
    let row = sqlx::query("SELECT page FROM events WHERE domain = ? AND root = ? AND sequence = ?")
        .bind(domain)
        .bind(root.to_vec())
        .bind(sequence)
        .fetch_one(&pool)
        .await
        .expect("the page");
    let mut page: Vec<u8> = row.get("page");
    // The kind of the event is the last words of its type url: one letter of it is changed, and no kind is named so.
    let at = page
        .windows(5)
        .rposition(|w| w == b"Asked" || w == b"anted" || w == b"pened" || w == b"Opened")
        .expect("a kind that ends as expected");
    page[at + 2] = b'#';
    sqlx::query("UPDATE events SET page = ? WHERE domain = ? AND root = ? AND sequence = ?")
        .bind(page)
        .bind(domain)
        .bind(root.to_vec())
        .bind(sequence)
        .execute(&pool)
        .await
        .expect("spoiled");
    pool.close().await;
}

/// A page of the daemon's own store that cannot be read is an error with a code, at every door that reads it: never "no such worker", an
/// empty list or a call that goes on as if the stream were whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_the_workers_stream_that_cannot_be_read_is_an_error_with_a_code_at_the_door() {
    let dir = TestDir::new("worker-door-spoiled-worker");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    spoil_page(&dir, "worker", worker_rules::worker_root(&worker), 0).await;
    let failure = keeper
        .call(CallId::from("resume"), resume(&worker))
        .await
        .expect_err("a stream that cannot be read");
    assert_eq!(refused_code(&failure), "store-unreadable", "{failure:?}");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_the_sessions_stream_that_cannot_be_read_is_an_error_with_a_code_at_the_door() {
    let dir = TestDir::new("worker-door-spoiled-session");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("resume"), resume(&worker))
        .await
        .expect("started");
    spoil_page(
        &dir,
        "session",
        worker_rules::session_root(&format!("{worker}.1")),
        0,
    )
    .await;
    let failure = keeper
        .call(
            CallId::from("stop"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect_err("a stream that cannot be read");
    assert_eq!(refused_code(&failure), "store-unreadable", "{failure:?}");
    // The refusal names the worker that the person gave, not the kind of stream.
    assert_eq!(refused_worker(&failure), worker, "{failure:?}");
    core.shutdown(Duration::ZERO).await;
}

/// A worker whose page cannot be read is one line of the list that says so, with its real name; the others are listed as ever.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_whose_record_cannot_be_read_is_one_line_that_says_so_and_the_others_are_listed_as_ever(
) {
    let dir = TestDir::new("worker-door-spoiled-list");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let spoiled = opened(&keeper, &core.views(), &dir).await;
    let whole = keeper
        .call(
            CallId::from("open-other"),
            open_in(dir.path().to_path_buf()),
        )
        .await
        .expect("opened")
        .worker;
    for worker in [&spoiled, &whole] {
        keeper
            .call(CallId::from(format!("resume-{worker}")), resume(worker))
            .await
            .expect("started");
    }
    // The list is a projection, and it reads a worker's session page only for a row that knows its session: the row is made by
    // WorkerOpened and the session number comes with SessionWanted, a later event. Spoiled between the two, the line would say "stopped"
    // (the interleaving that failed once under load). So both are waited for to have their session before a page is spoiled.
    tokio::time::timeout(
        Duration::from_secs(10),
        core.views().until_workers(|rows| {
            [&spoiled, &whole]
                .iter()
                .all(|w| rows.iter().any(|r| &r.name == *w && r.session > 0))
        }),
    )
    .await
    .expect("both have their session in the list")
    .expect("the workers");
    spoil_page(
        &dir,
        "session",
        worker_rules::session_root(&format!("{spoiled}.1")),
        0,
    )
    .await;
    let lines = keeper
        .call(CallId::from("list"), WorkerCall::List)
        .await
        .expect("the list is not taken away by one page")
        .lines;
    let state = |name: &str| {
        lines
            .iter()
            .find(|l| l.name == name)
            .map(|l| l.state.as_str())
    };
    assert_eq!(state(&spoiled), Some("unreadable"), "{lines:?}");
    // The other is listed as ever: its own state, no matter which.
    assert!(
        state(&whole).is_some_and(|state| state != "unreadable"),
        "{lines:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

/// The list of the runs that live cannot be read when the daemon begins: it answers all the same, and the door says what the matter is,
/// instead of the daemon waiting for ever behind a log line. When the list can be read the door serves again.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_whose_list_of_runs_cannot_be_read_answers_at_its_start_and_its_door_says_what_the_matter_is(
) {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, SqlitePool};
    let dir = TestDir::new("worker-door-unreadable-looks");
    // Once the store is made, its list of runs becomes a view over what is not there: reading it is an error, and nothing else is spoiled.
    core(&dir, true).await.shutdown(Duration::ZERO).await;
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(dir.path().join("sessions.db"))
            .create_if_missing(true),
    )
    .await
    .expect("the store");
    sqlx::query("DROP TABLE new_looks")
        .execute(&pool)
        .await
        .expect("dropped");
    sqlx::query("CREATE VIEW new_looks AS SELECT * FROM nothing_is_here")
        .execute(&pool)
        .await
        .expect("the view");
    pool.close().await;
    let core = tokio::time::timeout(Duration::from_secs(30), core(&dir, true))
        .await
        .expect("the daemon answers at its start although the list cannot be read");
    let failure = core
        .worker_keeper()
        .call(CallId::from("list"), WorkerCall::List)
        .await
        .expect_err("not served while the list of runs cannot be read");
    let WorkerFailure::Unavailable { why } = failure else {
        panic!("{failure:?}");
    };
    assert!(why.contains("list of runs"), "{why}");
    core.shutdown(Duration::ZERO).await;
}

/// A run that the record still says is idle or working while nobody holds the lock of its session is not one that lives: the list says
/// "stopped" at once, and not "idle" until the daemon has noticed the loss. A lock that is held is a runner that lives.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_whose_run_the_record_says_is_idle_while_its_lock_is_free_is_listed_as_stopped_and_one_whose_lock_is_held_as_idle(
) {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, SqlitePool};
    for (free, wanted) in [(true, "stopped"), (false, "idle")] {
        let dir = TestDir::new(if free {
            "worker-door-list-lock-free"
        } else {
            "worker-door-list-lock-held"
        });
        let runners: Arc<dyn session_app::Runners> = if free {
            Arc::new(StaleRecord(std::sync::atomic::AtomicBool::new(true)))
        } else {
            Arc::new(session_app::NoRunners)
        };
        let core = core_full(&dir, true, None, runners).await;
        let keeper = core.worker_keeper();
        let worker = opened(&keeper, &core.views(), &dir).await;
        let place = keeper
            .call(CallId::from("the-call"), resume(&worker))
            .await
            .expect("started")
            .run
            .expect("a run");
        // The list is a projection: the start is waited for to be in it before the record of the run is changed, or the projection of the
        // start folds after the change and the run is told as ended by a session that has not yet been told to start.
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let lines = keeper
                    .call(CallId::from("starting"), WorkerCall::List)
                    .await
                    .expect("the list")
                    .lines;
                if lines
                    .iter()
                    .any(|l| l.name == worker && l.state == "starting")
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the start is in the list");
        // The record of the run, as its runner left it: idle.
        let pool = SqlitePool::connect_with(
            SqliteConnectOptions::new().filename(dir.path().join("sessions.db")),
        )
        .await
        .expect("the store");
        sqlx::query(
            "INSERT OR REPLACE INTO new_runs (root, run, session, state, seq) VALUES (?1, ?2, ?3, 'idle', 1)",
        )
        .bind(place.run.as_bytes())
        .bind(&place.run)
        .bind(&place.session)
        .execute(&pool)
        .await
        .expect("a row");
        pool.close().await;
        let lines = keeper
            .call(CallId::from("list"), WorkerCall::List)
            .await
            .expect("the list")
            .lines;
        let state = lines
            .iter()
            .find(|l| l.name == worker)
            .map(|l| l.state.as_str());
        assert_eq!(state, Some(wanted), "lock free: {free}");
        core.shutdown(Duration::ZERO).await;
    }
}

/// What the door answers to a stop: for a worker that rests, that it had no run and that the stop is over; for one that runs, that it had
/// one (the answer then waits for the run to end, and says `over` only when it has).
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_says_whether_the_worker_had_a_run_and_whether_the_stop_is_over() {
    let dir = TestDir::new("worker-door-stop-answer");
    let core = core(&dir, true).await;
    let keeper = core.worker_keeper();
    let resting = opened(&keeper, &core.views(), &dir).await;
    let stopped = keeper
        .call(
            CallId::from("stop-resting"),
            WorkerCall::Stop {
                worker: resting.clone(),
            },
        )
        .await
        .expect("stopped");
    assert!(!stopped.had_run, "{stopped:?}");
    assert!(stopped.over, "{stopped:?}");
    core.shutdown(Duration::ZERO).await;
}

/// A worker whose run lives is told that it had one; and a run that does not end within the time that the answer waits is not said to be
/// over: the stop is recorded, and the person is told that it is not over yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_of_a_worker_that_runs_says_that_it_had_a_run_and_that_it_is_not_over_while_the_run_does_not_end(
) {
    let dir = TestDir::new("worker-door-stop-runs");
    // No runner comes and none is lost: the run lives for as long as the test looks.
    let core = core_full(&dir, true, None, Arc::new(NoLock)).await;
    let keeper = core.worker_keeper();
    let worker = opened(&keeper, &core.views(), &dir).await;
    keeper
        .call(CallId::from("resume"), resume(&worker))
        .await
        .expect("started");
    let stopped = keeper
        .call(
            CallId::from("stop-runs"),
            WorkerCall::Stop {
                worker: worker.clone(),
            },
        )
        .await
        .expect("stopped");
    assert!(stopped.had_run, "{stopped:?}");
    assert!(!stopped.over, "{stopped:?}");
    core.shutdown(Duration::ZERO).await;
}
