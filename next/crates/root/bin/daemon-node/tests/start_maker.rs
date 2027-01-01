//! The reactor `start-maker` on a real application: the session wants a start, the reading is done, and what came of it is recorded in
//! the session: the start made, with the launch, or refused. No run is begun here: the way to the runs is not part of this test.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use session::default_session::DefaultSession;
use session::domain::{OpensAs, SessionClient, SessionEvent, SessionRoot};
use session_app::default_start_maker::DefaultStartMaker;
use session_app::{Admission, Making, Refused, StartMaking};
use test_dir::TestDir;
use words_v2::domain::{Kind, Message, Opening, Piece, Place, Server, Setup, Urgency, Waits};

const SESSION: &str = "call-9";

struct Fake(Result<Admission, Refused>);

/// A reading that waits, on its own thread, until a second reading is under way, and says whether one came: it is reached by two streams
/// at once or by none that the other waits for.
struct Meets {
    inner: Result<Admission, Refused>,
    here: std::sync::Mutex<usize>,
    more: std::sync::Condvar,
    met: std::sync::atomic::AtomicUsize,
}

impl Making for Meets {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        let mut here = self.here.lock().expect("lock");
        *here += 1;
        self.more.notify_all();
        let (here, _) = self
            .more
            .wait_timeout_while(here, Duration::from_secs(10), |here| *here < 2)
            .expect("wait");
        if *here >= 2 {
            self.met.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        self.inner.clone()
    }
}

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        self.0.clone()
    }
}

fn admission() -> Admission {
    Admission {
        library_home: String::new(),
        leave_out: Vec::new(),
        program: "claude".into(),
        model: "haiku".into(),
        effort: String::new(),
        permissions: String::new(),
        guidance: vec![Piece {
            name: "default".into(),
            id: "g1".into(),
            text: "be brief".into(),
            files: vec![],
        }],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![Server {
            name: "search".into(),
            id: "s1".into(),
        }],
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
        trusted: false,
    }
}

fn at(s: i64) -> Timestamp {
    Timestamp::constant(s, 0)
}

async fn app(dir: &TestDir, making: Result<Admission, Refused>) -> Arc<App<Arc<SqliteStore>>> {
    app_with(dir, Arc::new(Fake(making))).await
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn app_with(dir: &TestDir, making: Arc<dyn Making>) -> Arc<App<Arc<SqliteStore>>> {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    registry
        .with(session::adapters::Session(DefaultSession::default()))
        .expect("session");
    registry
        .with(session_app::adapters::StartMaker(DefaultStartMaker {
            making: StartMaking::new(making),
        }))
        .expect("start maker");
    Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app"),
    )
}

async fn open(app: &Arc<App<Arc<SqliteStore>>>, id: u8) {
    open_as(app, SESSION, id).await;
}

async fn open_as(app: &Arc<App<Arc<SqliteStore>>>, session: &str, id: u8) {
    let root = SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(session)));
    SessionClient::new(Arc::clone(app))
        .open_session(root)
        .opening(Opening {
            name: session.into(),
            worker: String::new(),
            kind: Kind::OneOff,
            role: "default".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/work".into(),
            directory: "/work".into(),
            own_directory: true,
            branch: String::new(),
        })
        .setup(Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        })
        .title(String::new())
        .messages(vec![Message {
            id: session.into(),
            text: "check the tests".into(),
            urgency: Urgency::Wake,
            from: "you".into(),
            accepted: at(1),
            may_wake: true,
        }])
        .yes(false)
        .may_miss(false)
        .opens_as(OpensAs::AtOnce)
        .until(at(60))
        .run_goes_on(String::new())
        .send_with(
            angzarr_embedded::SendOptions::new(Uuid::from_bytes([id; 16]))
                .within(Duration::from_secs(10)),
        )
        .await
        .expect("opened");
}

async fn events(app: &Arc<App<Arc<SqliteStore>>>) -> Vec<SessionEvent> {
    events_of(app, SESSION).await
}

async fn events_of(app: &Arc<App<Arc<SqliteStore>>>, session: &str) -> Vec<SessionEvent> {
    let cover = Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(session))),
        edition: None,
    };
    app.events(&cover)
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| SessionEvent::from_any(any).ok())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_is_wanted_is_made_with_the_launch_the_reading_gave() {
    let dir = TestDir::new("start-maker-made");
    let app = app(&dir, Ok(admission())).await;
    open(&app, 1).await;
    app.quiet().await;
    let events = events(&app).await;
    let made: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::StartMade(m) => Some(m),
            _ => None,
        })
        .collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].launch.run, "call-9.1");
    assert_eq!(made[0].launch.model, "haiku");
    assert_eq!(made[0].launch.servers[0].id, "s1");
    assert_eq!(
        made[0].launch.owed.len(),
        1,
        "the session added what it owes"
    );
    let _ = app.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_is_refused_ends_a_one_off_session_and_says_why() {
    let dir = TestDir::new("start-maker-refused");
    let app = app(
        &dir,
        Err(Refused::Role {
            detail: "no-such-role".into(),
            roles: vec![],
        }),
    )
    .await;
    open(&app, 2).await;
    app.quiet().await;
    let events = events(&app).await;
    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::StartRefused(r) if r.detail == "no-such-role")));
    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::SessionEnded(_))));
    assert!(!events
        .iter()
        .any(|e| matches!(e, SessionEvent::StartMade(_))));
    let _ = app.shutdown(Duration::ZERO).await;
}

/// Angzarr hands a handler the events of up to eight streams at once (since `bcaad276`). The start-maker reads a start for each session
/// on a thread of its own and holds nothing between the streams: two sessions that want a start at the same time are read together, and
/// each gets its own start made. A reading that waits for the other one would wait its ten seconds out if they came one after the other.
#[tokio::test(flavor = "multi_thread")]
async fn the_starts_of_two_sessions_are_read_at_once_and_each_is_made_for_its_own() {
    let dir = TestDir::new("start-maker-two-at-once");
    let making = Arc::new(Meets {
        inner: Ok(admission()),
        here: std::sync::Mutex::new(0),
        more: std::sync::Condvar::new(),
        met: std::sync::atomic::AtomicUsize::new(0),
    });
    let app = app_with(&dir, Arc::clone(&making) as Arc<dyn Making>).await;
    open_as(&app, "call-a", 3).await;
    open_as(&app, "call-b", 4).await;
    app.quiet().await;
    assert_eq!(
        making.met.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "both readings were under way together"
    );
    for session in ["call-a", "call-b"] {
        let made: Vec<_> = events_of(&app, session)
            .await
            .into_iter()
            .filter_map(|e| match e {
                SessionEvent::StartMade(m) => Some(m.launch.run),
                _ => None,
            })
            .collect();
        assert_eq!(made, vec![format!("{session}.1")], "{session}");
    }
    let _ = app.shutdown(Duration::ZERO).await;
}
