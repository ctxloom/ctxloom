//! The person's calls on the workers of the new core: each is a command of the page's `worker`, from the person, and the answer is the
//! aggregate's, whole. A call repeated under the same id is the same answer; a refusal has its code and what to do.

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

async fn core(dir: &TestDir, role_there: bool) -> NewCore {
    let next = std::sync::atomic::AtomicU8::new(1);
    let clock = worker_test_support::SharedClock::open(dir.path()).expect("a clock");
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: dir.path().join("session-doors"),
        fs: fs(),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake(role_there)),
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
    })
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
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send(Uuid::from_bytes([1; 16]), Duration::from_secs(10))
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
