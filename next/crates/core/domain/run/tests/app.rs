//! The run through a real `App` on SQLite, with a restart in between: what the store folds after it was reopened is what
//! it folded before, and the run goes on from there as if it had never been closed.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use run::default_run::DefaultRun;
use run::domain::{RunClient, RunEvent, RunRoot};
use words::domain::{Ending, Loadout, Text, TurnEnd, Way};

type Shop = App<Arc<SqliteStore>>;

const LIMIT: Duration = Duration::from_secs(10);

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn open(file: &Path) -> Shop {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(file, &connect::Settings::default())
            .await
            .expect("the store opens"),
    ));
    let mut registry = Registry::new();
    run::register_run(&mut registry, DefaultRun::default).expect("registered");
    App::builder(store, registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .start()
        .await
        .expect("the app starts")
}

/// The id of a command: the same id is the same command.
fn command(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn uuid() -> Uuid {
    Uuid::from_bytes([7; 16])
}

fn client(app: &Arc<Shop>) -> RunClient {
    RunClient::new(Arc::clone(app))
}

/// Every event of the run's stream, in order, as the run's own type.
async fn recorded(app: &Shop) -> Vec<RunEvent> {
    let cover = Cover {
        aggregate: "run".to_owned(),
        root: Some(uuid()),
        edition: None,
    };
    let pages = app.events(&cover).await.expect("the stream reads");
    pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .map(|any| RunEvent::from_any(any).expect("a run's event"))
        .collect()
}

fn text(id: &str, way: Way) -> Text {
    Text {
        id: id.to_owned(),
        text: format!("words of {id}"),
        way,
        from: "alice".to_owned(),
        retry: false,
    }
}

fn names(events: &[RunEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            RunEvent::RunBegun(_) => "RunBegun",
            RunEvent::MessagePosted(_) => "MessagePosted",
            RunEvent::MessageHandedOver(_) => "MessageHandedOver",
            RunEvent::StopAsked(_) => "StopAsked",
            RunEvent::AgentStarted(_) => "AgentStarted",
            RunEvent::TurnStarted(_) => "TurnStarted",
            RunEvent::TurnEnded(_) => "TurnEnded",
            RunEvent::MessageRefused(_) => "MessageRefused",
            RunEvent::MessageMaybeGiven(_) => "MessageMaybeGiven",
            RunEvent::PermissionAsked(_) => "PermissionAsked",
            RunEvent::PermissionEnded(_) => "PermissionEnded",
            RunEvent::RunOver(_) => "RunOver",
            RunEvent::LimitWaiting(_) => "LimitWaiting",
            RunEvent::ClearAsked(_) => "ClearAsked",
            RunEvent::ClearDue(_) => "ClearDue",
            RunEvent::TextWritten(_) => "TextWritten",
            RunEvent::GuidanceGiven(_) => "GuidanceGiven",
        })
        .collect()
}

fn root() -> RunRoot {
    RunRoot::of(uuid())
}

/// A run begun, its agent ready, one message handed over and one that waits; the App is shut down. Returns the record.
async fn before_the_restart(file: &Path) -> Vec<RunEvent> {
    let app = Arc::new(open(file).await);
    let c = client(&app);
    let loadout = Loadout {
        role: "worker".to_owned(),
        program: "claude".to_owned(),
        ways: vec![Way::Wake, Way::Steer],
        fragments: Vec::new(),
        library_folder: String::new(),
        library_home: String::new(),
        items: Vec::new(),
        ..Loadout::default()
    };
    let begun = c
        .begin_run(root())
        .worker("amber-quiet-heron")
        .loadout(loadout.clone())
        .resume("")
        .protocol(1)
        .send(command(1), LIMIT)
        .await
        .expect("begins");
    assert_eq!(
        names(
            &begun
                .accepted()
                .expect("accepted")
                .events()
                .expect("events")
        ),
        ["RunBegun"]
    );
    let started = c
        .record_agent_started(root())
        .conversation("c1")
        .pid(7)
        .process_started("t")
        .send("started", LIMIT)
        .await
        .expect("recorded");
    assert_eq!(names(&started.events().expect("events")), ["AgentStarted"]);
    let first = c
        .post_message(root())
        .text(text("m1", Way::Wake))
        .send(command(2), LIMIT)
        .await
        .expect("sent");
    let first = first
        .accepted()
        .expect("accepted")
        .events()
        .expect("events");
    assert_eq!(names(&first), ["MessagePosted"], "a post decides nothing");
    let handed = c
        .record_ready_for_hand_over(root())
        .send("ready-1", LIMIT)
        .await
        .expect("recorded");
    assert_eq!(
        names(&handed.events().expect("events")),
        ["MessageHandedOver"]
    );
    let second = c
        .post_message(root())
        .text(text("m2", Way::Wake))
        .send(command(3), LIMIT)
        .await
        .expect("sent");
    assert_eq!(
        names(
            &second
                .accepted()
                .expect("accepted")
                .events()
                .expect("events")
        ),
        ["MessagePosted"]
    );

    let before = recorded(&app).await;
    app.shutdown(Duration::from_secs(5)).await;
    drop(c);
    drop(app);
    before
}

/// The same stream from the file, read and run on in a new App: it holds what the first held.
async fn after_the_restart(file: &Path, before: Vec<RunEvent>) -> Arc<Shop> {
    // After: the same stream from the file.
    let app = Arc::new(open(file).await);
    let after = recorded(&app).await;
    assert_eq!(after, before, "the record is what it was");
    assert_eq!(
        DefaultRun::folded(after),
        DefaultRun::folded(before),
        "its fold is the fold from before"
    );

    app
}

/// The App's own fold is the same state: m1 is known, a turn runs, so m2 waits and goes when that turn ends.
async fn the_run_goes_on(app: &Arc<Shop>) {
    let c = client(app);
    // The App's own fold is the same state: it knows m1 and refuses to hand it over again, it knows that a turn runs, so m2
    // waits, and it hands m2 over when that turn ends.
    let again = c
        .post_message(root())
        .text(text("m1", Way::Wake))
        .send(command(4), LIMIT)
        .await
        .expect("sent");
    assert_eq!(
        names(
            &again
                .accepted()
                .expect("accepted")
                .events()
                .expect("events")
        ),
        [] as [&str; 0]
    );
    let ended = c
        .record_turn_ended(root())
        .messages(vec!["m1".to_owned()])
        .how(TurnEnd::Answered)
        .text("done")
        .goes_on(false)
        .send("ended-m1", LIMIT)
        .await
        .expect("recorded");
    let ended = ended.events().expect("events");
    assert_eq!(names(&ended), ["TurnEnded", "MessageHandedOver"]);
    assert!(matches!(&ended[1], RunEvent::MessageHandedOver(h) if h.message == "m2"));
}

/// The end, once: after a stop, whatever the program did.
async fn the_end_is_recorded_once(app: &Arc<Shop>) {
    let c = client(app);
    let stop = c
        .stop_run(root())
        .send(command(5), LIMIT)
        .await
        .expect("sent");
    assert_eq!(names(&stop.events().expect("events")), ["StopAsked"]);
    let over = c
        .record_run_over(root())
        .ending(Ending::Exited)
        .code(0)
        .signal(0)
        .detail("")
        .send("over", LIMIT)
        .await
        .expect("recorded");
    let over = over.events().expect("events");
    assert!(matches!(over.as_slice(), [RunEvent::RunOver(o)] if o.ending == Ending::Stopped));
    let twice = c
        .record_run_over(root())
        .ending(Ending::Killed)
        .code(0)
        .signal(9)
        .detail("")
        .send("over-again", LIMIT)
        .await
        .expect("recorded");
    assert_eq!(twice.events().expect("events"), []);
    app.shutdown(Duration::from_secs(5)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fold_after_reopening_equals_the_one_before_and_the_run_goes_on() {
    let dir = test_dir::TestDir::new("run-app");
    let file = dir.path().join("run.db");
    let before = before_the_restart(&file).await;
    let app = after_the_restart(&file, before).await;
    the_run_goes_on(&app).await;
    the_end_is_recorded_once(&app).await;
}
