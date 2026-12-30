//! The new core as the daemon composes it: its own store, its own door, the person's door asking it to open the session of a one-off
//! request. Opened, the session wants a start, which the start-maker makes; the run's key and the record of its door are there before.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::Payload as _;
use angzarr_embedded::SignedDuration;
use daemon_node::new_core::{session_name, NewCore, NewCoreSettings};
use session::domain::SessionEvent;
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Place, Server, Waits};
use worker_ports::{CallId, OpenSession, SessionRefusal};

struct Fake(Result<Admission, Refused>);

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        self.0.clone()
    }
}

fn admission() -> Admission {
    Admission {
        program: "claude".into(),
        model: "haiku".into(),
        effort: String::new(),
        permissions: String::new(),
        guidance: vec![],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![Server {
            name: "search".into(),
            id: "s1".into(),
        }],
        place: Place::default(),
        waits: Waits::default(),
        program_titles: false,
        model_for_titles: false,
        missing: vec!["server search is held back".into()],
    }
}

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

async fn core(dir: &TestDir, making: Result<Admission, Refused>) -> NewCore {
    let next = std::sync::atomic::AtomicU8::new(1);
    NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: dir.path().join("session-doors"),
        fs: fs(),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake(making)),
        clock: Arc::new(real_time_clock(dir.path())),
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

fn asked() -> OpenSession {
    OpenSession {
        role: "default".into(),
        directory: "/work".into(),
        text: "check the tests".into(),
        degraded: false,
    }
}

async fn events(core: &NewCore, session: &str) -> Vec<SessionEvent> {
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
        .filter_map(|any| SessionEvent::from_any(any).ok())
        .collect()
}

/// The application is quiet when nothing is owed, except what waits for a runner that is not attached, which is never quiet: a moment.
async fn settled(core: &NewCore) {
    let app = core.app();
    let _ = tokio::time::timeout(Duration::from_secs(2), app.quiet()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_opens_a_session_whose_start_is_made_and_whose_door_has_a_record() {
    let dir = TestDir::new("new-core-opens");
    let core = core(&dir, Ok(admission())).await;
    let opened = core
        .keeper()
        .open_session(CallId::from("call-7"), asked())
        .await
        .expect("opened");
    assert_eq!(
        (opened.session.as_str(), opened.run.as_str()),
        ("call-7", "call-7.1")
    );
    assert_eq!(opened.notes, ["server search is held back"]);
    assert!(
        fs().read(&opened.record).is_ok(),
        "the record of the run's door is written"
    );
    settled(&core).await;
    let events = events(&core, "call-7").await;
    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::SessionOpened(_))));
    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::StartMade(_))));
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_call_twice_is_one_session_and_the_same_answer() {
    let dir = TestDir::new("new-core-twice");
    let core = core(&dir, Ok(admission())).await;
    let first = core
        .keeper()
        .open_session(CallId::from("call-8"), asked())
        .await
        .expect("opened");
    let second = core
        .keeper()
        .open_session(CallId::from("call-8"), asked())
        .await
        .expect("opened again");
    assert_eq!(first, second);
    settled(&core).await;
    let opened = events(&core, "call-8")
        .await
        .iter()
        .filter(|e| matches!(e, SessionEvent::SessionOpened(_)))
        .count();
    assert_eq!(opened, 1);
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_that_is_not_there_is_refused_with_the_roles_and_nothing_is_recorded() {
    let dir = TestDir::new("new-core-refused");
    let core = core(
        &dir,
        Err(Refused::Role {
            detail: "no-such-role".into(),
            roles: vec!["developer".into()],
        }),
    )
    .await;
    let refused = core
        .keeper()
        .open_session(CallId::from("call-9"), asked())
        .await
        .expect_err("refused");
    assert_eq!(
        refused,
        SessionRefusal::NoSuchRole {
            role: "default".into(),
            roles: vec!["developer".into()]
        }
    );
    assert!(events(&core, "call-9").await.is_empty());
    core.shutdown(Duration::ZERO).await;
}

#[test]
fn a_dot_in_the_call_is_not_kept_in_the_name_of_the_session() {
    assert_eq!(session_name("a.b"), "a-b");
}

/// The clock of a test home, set to the machine's moment: angzarr stamps its events with the real time, so an alarm falls due on this clock
/// when the test moves it past the time the event says (the home's own clock starts in 2027, which is after every alarm of today).
fn real_time_clock(home: &std::path::Path) -> worker_test_support::SharedClock {
    let clock = worker_test_support::SharedClock::open(home).expect("a clock");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time");
    clock
        .set(worker_ports::At::from_unix(now))
        .expect("the clock is set");
    clock
}
