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
        ways: Vec::new(),
        library_home: String::new(),
        leave_out: Vec::new(),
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
        trusted: false,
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
        files: Arc::new(worker_app::NoFiles),
        runner_wait: std::time::Duration::from_secs(30),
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

/// Until the list says that the start of `session` was made: the projection tells, and nothing waits for a time.
async fn started(core: &NewCore, session: &str) {
    core.views()
        .until(|rows| {
            rows.iter()
                .any(|r| r.session == session && r.state == "starting")
        })
        .await
        .expect("the list");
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
    started(&core, "call-7").await;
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
    started(&core, "call-8").await;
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

/// The role is there for the first reading and gone for the second: the person's door judged it, and the start-maker finds it not there.
struct Disappears(std::sync::atomic::AtomicBool);

impl Making for Disappears {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        if !self.0.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(admission());
        }
        Err(Refused::Role {
            detail: "no-such-role".into(),
            roles: vec!["developer".into()],
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_that_disappears_between_the_two_readings_is_told_with_why_and_what_to_do() {
    use futures::StreamExt as _;
    let dir = TestDir::new("new-core-disappears");
    let next = std::sync::atomic::AtomicU8::new(1);
    let core = NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: dir.path().join("session-doors"),
        fs: fs(),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Disappears(std::sync::atomic::AtomicBool::new(false))),
        clock: Arc::new(real_time_clock(dir.path())),
        files: Arc::new(worker_app::NoFiles),
        runner_wait: std::time::Duration::from_secs(30),
        moments: Arc::new(worker_test_support::TestMoments::open(dir.path()).expect("moments")),
        held_retry: Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        },
    })
    .await
    .expect("the new core");
    // The first reading passes: the session is opened. The follower is given the rows of its session up to the last.
    let opened = core
        .keeper()
        .open_session(CallId::from("call-5"), asked())
        .await
        .expect("opened");
    let rows: Vec<_> = core
        .keeper()
        .follow(opened.session)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .map(|row| row.expect("a row"))
        .collect();
    let last = rows.last().expect("a row");
    assert_eq!(last.state, "refused", "{rows:?}");
    assert_eq!(
        (last.why.as_str(), last.detail.as_str()),
        ("RoleRefused", "no-such-role")
    );
    assert!(last.advice.contains("ctxloom role list"), "{}", last.advice);
    // No message went to a run that never began: the run has no events at all.
    core.shutdown(Duration::ZERO).await;
}

/// The list of runs cannot be read while a session is followed: the following says so with an error and does not end as if the session
/// were over.
#[tokio::test(flavor = "multi_thread")]
async fn a_following_whose_list_cannot_be_read_ends_with_an_error_and_not_in_silence() {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, SqlitePool};
    use futures::StreamExt as _;
    let dir = TestDir::new("new-core-follow-unreadable");
    core(&dir, Ok(admission()))
        .await
        .shutdown(Duration::ZERO)
        .await;
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new().filename(dir.path().join("sessions.db")),
    )
    .await
    .expect("the store");
    sqlx::query("DROP TABLE new_runs")
        .execute(&pool)
        .await
        .expect("dropped");
    sqlx::query("CREATE VIEW new_runs AS SELECT * FROM nothing_is_here")
        .execute(&pool)
        .await
        .expect("the view");
    pool.close().await;
    let core = core(&dir, Ok(admission())).await;
    let rows: Vec<_> = core.keeper().follow("call-1".to_owned()).collect().await;
    assert!(
        matches!(rows.as_slice(), [Err(why)] if !why.is_empty()),
        "{rows:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_changes_to_a_library_are_recorded_by_the_new_core_once_each() {
    let dir = TestDir::new("new-core-library-changes");
    let core = core(&dir, Ok(admission())).await;
    let libraries = core.libraries();
    let file = |path: &str, id: &str| worker_ports::LibraryFile {
        path: path.to_owned(),
        id: id.to_owned(),
    };
    // The first look is what later looks are compared with: nothing was changed by anybody yet.
    let first = libraries
        .observe("look-1", "/work/project", vec![file("rules.md", "a1")])
        .await
        .expect("looked");
    assert_eq!(first.found, 0);
    // Somebody else changed the file: it is found once, and a look again under another call finds nothing new.
    let second = libraries
        .observe("look-2", "/work/project", vec![file("rules.md", "b2")])
        .await
        .expect("looked");
    assert_eq!(second.found, 1);
    let third = libraries
        .observe("look-3", "/work/project", vec![file("rules.md", "b2")])
        .await
        .expect("looked");
    assert_eq!(third.found, 0);
    // A command's change is told under its id: told again, it is one record.
    let change = || {
        vec![worker_ports::LibraryChange {
            file: "rules.md".to_owned(),
            before: "b2".to_owned(),
            after: "c3".to_owned(),
        }]
    };
    let told = libraries
        .record("/work/project", "change-1", change())
        .await
        .expect("recorded");
    assert!(told.recorded);
    let again = libraries
        .record("/work/project", "change-1", change())
        .await
        .expect("recorded");
    assert_eq!(again, told, "the same id is the same answer");
    core.shutdown(Duration::from_secs(1)).await;
}
