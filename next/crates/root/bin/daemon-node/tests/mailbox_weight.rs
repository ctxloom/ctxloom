#![allow(
    clippy::disallowed_methods,
    reason = "a test reads the size of the files of its own home"
)]
//! What the one mailbox costs at its heaviest: forty messages of the most that one may hold (512 KiB) wait for a worker that rests, and its
//! start is passed all of them, in one event of the worker's own stream. The agent is not here: nobody runs what is posted, and the policy
//! `MessagesToRun` holds what it cannot send.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Payload as _;
use angzarr_embedded::SignedDuration;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Kind, Message, Place, Urgency, Waits};
use worker_v2::domain::{WorkerClient, WorkerRoot};

const LIMIT: Duration = Duration::from_secs(10);
const WORKER: &str = "brisk-copper-moth";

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

/// The clock of the home, set to the machine's moment: angzarr stamps its events with the real time.
fn clock(home: &std::path::Path) -> worker_test_support::SharedClock {
    let clock = worker_test_support::SharedClock::open(home).expect("a clock");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time");
    clock
        .set(worker_ports::At::from_unix(now))
        .expect("the clock is set");
    clock
}

async fn core(dir: &TestDir) -> NewCore {
    let next = std::sync::atomic::AtomicU8::new(1);
    NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: dir.path().join("session-doors"),
        fs: fs(),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake),
        clock: Arc::new(clock(dir.path())),
        files: Arc::new(worker_app::NoFiles),
        runner_wait: Duration::from_secs(30),
        moments: Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments")),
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

const MESSAGES: usize = 40;
const SIZE: usize = 512 * 1024;

async fn open_own(core: &NewCore) {
    WorkerClient::new(core.app())
        .open_worker(root(WORKER))
        .name(WORKER.to_owned())
        .kind(Kind::Own)
        .role("default".to_owned())
        .orchestrator(String::new())
        .orchestrator_in_container(false)
        .project("/work".to_owned())
        .title(String::new())
        .message(Message {
            id: "unused".into(),
            text: String::new(),
            urgency: Urgency::Wake,
            from: String::new(),
            accepted: angzarr_embedded::Timestamp::constant(1, 0),
            may_wake: false,
            place: 0,
        })
        .has_message(false)
        .directory("/work".to_owned())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("opened");
}

async fn events(core: &NewCore) -> Vec<worker_v2::domain::WorkerEvent> {
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::worker_root(WORKER))),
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

/// Forty messages of 512 KiB wait for a worker that rests; its start is passed all of them, once and in order. What it costs is written
/// to the test's own output (`--no-capture`): the time to accept them, the time from the resume to the one event that holds them, and its size.
#[tokio::test(flavor = "multi_thread")]
async fn forty_messages_of_the_most_wait_for_a_worker_that_rests_and_its_start_gets_all_once_in_order(
) {
    let dir = TestDir::new("mailbox-weight");
    let core = core(&dir).await;
    open_own(&core).await;
    let began = std::time::Instant::now();
    for n in 0..MESSAGES {
        WorkerClient::new(core.app())
            .send_to_worker(root(WORKER))
            .message(Message {
                id: format!("m{n:02}"),
                text: "x".repeat(SIZE),
                urgency: Urgency::Wake,
                from: "you".into(),
                accepted: angzarr_embedded::Timestamp::constant(1, 0),
                may_wake: false,
                place: 0,
            })
            .name(WORKER.to_owned())
            .send_with(
                angzarr_embedded::SendOptions::new(Uuid::from_bytes(
                    [10 + u8::try_from(n).unwrap(); 16],
                ))
                .within(LIMIT),
            )
            .await
            .expect("accepted: no limit on what waits");
    }
    let accepting = began.elapsed();
    let resumed = std::time::Instant::now();
    WorkerClient::new(core.app())
        .resume_worker(root(WORKER))
        .may_miss(false)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([99; 16])).within(LIMIT))
        .await
        .expect("resumed");
    // The session starts, the start is made, the session tells the worker that it is set up, and the worker passes all that it owes on.
    let passed = loop {
        let found: Vec<_> = events(&core)
            .await
            .into_iter()
            .filter_map(|e| match e {
                worker_v2::domain::WorkerEvent::MessagesPassedOn(p) => Some(p),
                _ => None,
            })
            .collect();
        if !found.is_empty() {
            break found;
        }
        assert!(resumed.elapsed() < Duration::from_secs(60), "no start came");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let waited = resumed.elapsed();
    assert_eq!(passed.len(), 1, "once");
    let ids: Vec<&str> = passed[0]
        .messages
        .iter()
        .map(|p| p.message.id.as_str())
        .collect();
    let expected: Vec<String> = (0..MESSAGES).map(|n| format!("m{n:02}")).collect();
    assert_eq!(
        ids,
        expected.iter().map(String::as_str).collect::<Vec<_>>(),
        "all, in order"
    );
    assert!(passed[0].messages.iter().all(|p| !p.passed_before));
    let bytes: usize = passed[0]
        .messages
        .iter()
        .map(|p| p.message.text.len())
        .sum();
    // What the store holds now: the forty messages accepted, and the one event that passes them on.
    let on_disk: u64 = ["sessions.db", "sessions.db-wal"]
        .iter()
        .filter_map(|name| std::fs::metadata(dir.path().join(name)).ok())
        .map(|m| m.len())
        .sum();
    println!("mailbox weight: the store holds {on_disk} bytes");
    println!(
        "mailbox weight: {MESSAGES} messages of {SIZE} bytes: accepted in {accepting:?}, passed on {waited:?} after the resume, one event of {bytes} bytes of text"
    );
    core.shutdown(Duration::ZERO).await;
}
