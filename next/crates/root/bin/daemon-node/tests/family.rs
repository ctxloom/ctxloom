//! `Family`, with the real policies over the application: the orchestrator opens children, is told what befalls them (each time), and a
//! close reaches the children with the margin that the page wants. The agent is not here.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, SignedDuration};
use daemon_node::new_core::{NewCore, NewCoreSettings};
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Kind, Message, Place, Urgency, Waits};
use worker_ports::{CallId, WorkerCall};
use worker_v2::domain::{Caller, WorkerClient, WorkerEvent, WorkerRoot};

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

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

async fn core(dir: &TestDir) -> NewCore {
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
        making: Arc::new(Fake),
        clock: Arc::new(clock),
        moments: Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments")),
        // No files: every worktree is refused, which is what some of these need.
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

/// An orchestrator that works in a worktree of its own.
async fn orchestrator(core: &NewCore) {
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
}

/// The orchestrator's agent asks for a child (the tool), which has no worktree to start in.
async fn child(core: &NewCore, name: &str, id: u8) {
    WorkerClient::new(core.app())
        .open_child(root(ORCHESTRATOR))
        .name(name.to_owned())
        .role("default".to_owned())
        .message(message(&format!("c-{name}"), ORCHESTRATOR))
        .title(String::new())
        .commit(String::new())
        .same_directory(false)
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([id; 16])).within(LIMIT))
        .await
        .expect("a child is wanted");
}

async fn events(core: &NewCore, worker: &str) -> Vec<WorkerEvent> {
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
        .filter_map(|any| WorkerEvent::from_any(any).ok())
        .collect()
}

/// What the orchestrator was told by ctxloom, in the order, as the texts that it was given.
async fn news(core: &NewCore) -> Vec<String> {
    events(core, ORCHESTRATOR)
        .await
        .into_iter()
        .filter_map(|e| match e {
            WorkerEvent::MessageAccepted(m) if m.message.from == "ctxloom" => Some(m.message.text),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_wanted_is_opened_in_the_directory_of_its_orchestrator() {
    let dir = TestDir::new("family-opens");
    let core = core(&dir).await;
    orchestrator(&core).await;
    child(&core, "brisk-copper-moth", 2).await;
    core.views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == "brisk-copper-moth" && w.role == "default")
        })
        .await
        .expect("the workers");
    let opened = events(&core, "brisk-copper-moth").await;
    let WorkerEvent::WorkerOpened(o) = &opened[0] else {
        panic!("opened: {opened:?}");
    };
    // Its worktree starts from what is committed where the orchestrator works, not from the main directory.
    assert_eq!(o.project, "/orch/tree");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_orchestrator_is_told_each_time_its_child_is_refused_a_worktree_and_not_only_the_first()
{
    let dir = TestDir::new("family-twice");
    let core = core(&dir).await;
    orchestrator(&core).await;
    child(&core, "brisk-copper-moth", 2).await;
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == ORCHESTRATOR && w.accepted >= 1))
        .await
        .expect("the workers");
    // The child is resumed (its worktree is wanted again) and is refused again.
    core.worker_keeper()
        .call(
            CallId::from("call-1"),
            WorkerCall::Resume {
                worker: "brisk-copper-moth".into(),
                may_miss: false,
            },
        )
        .await
        .expect("resumed");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == ORCHESTRATOR && w.accepted >= 2))
        .await
        .expect("the workers");
    let told = news(&core).await;
    assert_eq!(
        told.iter().filter(|t| t.contains("no worktree")).count(),
        2,
        "{told:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_of_the_parent_gives_each_child_less_time_than_the_parent_has() {
    let dir = TestDir::new("family-margin");
    let core = core(&dir).await;
    orchestrator(&core).await;
    child(&core, "brisk-copper-moth", 2).await;
    core.views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == "brisk-copper-moth" && w.role == "default")
        })
        .await
        .expect("the workers");
    let until = angzarr_embedded::Timestamp::UNIX_EPOCH
        + Duration::from_secs(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time")
                .as_secs()
                + 600,
        );
    WorkerClient::new(core.app())
        .close_worker(root(ORCHESTRATOR))
        .name(ORCHESTRATOR.to_owned())
        .caller(Caller {
            person: true,
            worker: String::new(),
        })
        .with_children(true)
        .until(until)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("asked");
    core.views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == "brisk-copper-moth" && w.state == "closed")
        })
        .await
        .expect("the workers");
    let theirs = events(&core, "brisk-copper-moth")
        .await
        .into_iter()
        .find_map(|e| match e {
            WorkerEvent::CloseAsked(c) => Some(c.until),
            _ => None,
        })
        .expect("the child was asked to close");
    // The page: the parent waits longer than the child has, by three seconds.
    assert_eq!(theirs, until - Duration::from_secs(3));
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_a_child_refuses_names_that_child_and_each_child_is_told_of_once() {
    let dir = TestDir::new("family-refused");
    let core = core(&dir).await;
    orchestrator(&core).await;
    // Two names that no worker has: the orchestrator writes to each, and each is refused as nobody.
    for (n, to) in ["nobody-one", "nobody-two"].into_iter().enumerate() {
        WorkerClient::new(core.app())
            .send_message(root(ORCHESTRATOR))
            .to(to.to_owned())
            .id(format!("s{n}"))
            .text("hello".to_owned())
            .urgency(Urgency::Wake)
            .send_with(
                angzarr_embedded::SendOptions::new(Uuid::from_bytes(
                    [20 + u8::try_from(n).unwrap(); 16],
                ))
                .within(LIMIT),
            )
            .await
            .expect("sent");
    }
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == ORCHESTRATOR && w.accepted >= 2))
        .await
        .expect("the workers");
    let told = news(&core).await;
    assert!(told.iter().any(|t| t.contains("nobody-one")), "{told:?}");
    assert!(told.iter().any(|t| t.contains("nobody-two")), "{told:?}");
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_a_child_refuses_is_told_to_its_orchestrator_naming_the_child() {
    let dir = TestDir::new("family-close-refused");
    let core = core(&dir).await;
    orchestrator(&core).await;
    child(&core, "brisk-copper-moth", 2).await;
    core.views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == "brisk-copper-moth" && w.role == "default")
        })
        .await
        .expect("the workers");
    // The child is closed by the person; the orchestrator, closing with its children, then asks the child again.
    core.worker_keeper()
        .call(
            CallId::from("call-1"),
            WorkerCall::Close {
                worker: "brisk-copper-moth".into(),
                with_children: false,
            },
        )
        .await
        .expect("the child is closed");
    core.views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == "brisk-copper-moth" && w.state == "closed")
        })
        .await
        .expect("the workers");
    // The close of the orchestrator names the child still: `CloseAsked.children` is what it had when asked.
    let until = angzarr_embedded::Timestamp::UNIX_EPOCH
        + Duration::from_secs(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time")
                .as_secs()
                + 600,
        );
    WorkerClient::new(core.app())
        .close_worker(root(ORCHESTRATOR))
        .name(ORCHESTRATOR.to_owned())
        .caller(Caller {
            person: true,
            worker: String::new(),
        })
        .with_children(true)
        .until(until)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("asked");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == ORCHESTRATOR && w.accepted >= 1))
        .await
        .expect("the workers");
    let told = news(&core).await;
    assert!(
        told.iter().any(|t| t.contains("brisk-copper-moth")),
        "{told:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

/// The worker no longer remembers the ids it has seen: a command that comes again, also after the daemon was ended and started, is
/// dropped by the platform by its id, and so is a fact.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_and_a_fact_that_come_again_after_the_daemon_was_ended_count_once() {
    let dir = TestDir::new("family-repeat");
    let first = core(&dir).await;
    orchestrator(&first).await;
    let say = |core: &NewCore, call: &'static str| {
        let keeper = core.worker_keeper();
        async move {
            keeper
                .call(
                    CallId::from(call),
                    WorkerCall::Send {
                        worker: ORCHESTRATOR.into(),
                        text: "hello".into(),
                        way: String::new(),
                    },
                )
                .await
                .expect("sent")
        }
    };
    say(&first, "call-1").await;
    let fact = |core: &NewCore| {
        let client = WorkerClient::new(core.app());
        async move {
            client
                .record_news(root(ORCHESTRATOR))
                .about("child".to_owned())
                .what("did something".to_owned())
                .todo(String::new())
                .id("news-1".to_owned())
                .send_with(angzarr_embedded::SendOptions::new("fact-1").within(LIMIT))
                .await
                .expect("told");
        }
    };
    fact(&first).await;
    first.shutdown(Duration::ZERO).await;
    // The daemon is started again, and the same call and the same fact come again.
    let second = core(&dir).await;
    say(&second, "call-1").await;
    fact(&second).await;
    let events = events(&second, ORCHESTRATOR).await;
    let from_person = events
        .iter()
        .filter(|e| matches!(e, WorkerEvent::MessageAccepted(m) if m.message.id == "call-1"))
        .count();
    let news = events
        .iter()
        .filter(|e| matches!(e, WorkerEvent::MessageAccepted(m) if m.message.from == "ctxloom"))
        .count();
    assert_eq!((from_person, news), (1, 1), "{events:?}");
    second.shutdown(Duration::ZERO).await;
}
