//! The worker in the daemon's new core, with the policies that the page puts around it, over the application and not scripted: a child is
//! opened (its worker, then its session, then the start that the start-maker makes), what the session records comes back to its worker, and
//! the list says it. The agent is not here: the runner is the other half.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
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

/// What the person's door will do for `OpenWorker`: the worker of a child with a directory of its own and a first message.
async fn open_child(core: &NewCore, id: u8) {
    WorkerClient::new(core.app())
        .open_worker(root(WORKER))
        .name(WORKER.to_owned())
        .kind(Kind::Child)
        .role("default".to_owned())
        .orchestrator("amber-quiet-heron".to_owned())
        .orchestrator_in_container(false)
        .project("/work".to_owned())
        .title(String::new())
        .message(Message {
            id: "m1".into(),
            text: "check the tests".into(),
            urgency: Urgency::Wake,
            from: "amber-quiet-heron".into(),
            accepted: angzarr_embedded::Timestamp::constant(1, 0),
            may_wake: true,
            place: 0,
        })
        .has_message(true)
        .directory("/work".to_owned())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([id; 16])).within(LIMIT))
        .await
        .expect("opened");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_opened_has_its_session_opened_its_start_made_and_is_told_so() {
    let dir = TestDir::new("worker-flow-child");
    let core = core(&dir).await;
    open_child(&core, 1).await;
    // The worker is opened; its session `<worker>.1` is opened by the policy; its start is made by the start-maker; the session tells
    // the worker that it is set up. Each is told by the list, and nothing waits for a time.
    let workers = core
        .views()
        .until_workers(|ws| ws.iter().any(|w| w.name == WORKER && w.state == "set up"))
        .await
        .expect("the workers");
    let w = workers.iter().find(|w| w.name == WORKER).expect("a row");
    assert_eq!(
        (w.role.as_str(), w.orchestrator.as_str()),
        ("default", "amber-quiet-heron")
    );
    assert_eq!(w.session, 1);
    // The list of sessions is a projector of its own, and may be behind the worker's: wait for it.
    core.views()
        .until(|ss| {
            ss.iter()
                .any(|s| s.session == "brisk-copper-moth.1" && s.state == "starting")
        })
        .await
        .expect("the sessions");
    core.shutdown(Duration::ZERO).await;
}
