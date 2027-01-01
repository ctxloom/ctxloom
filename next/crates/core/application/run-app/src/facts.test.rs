//! What a fact that the store refuses does: it is told again under its first id, before any other, until it is taken, and nothing but the
//! clock lets it wait. No test waits for real time: the clock is the test's, and it moves it.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its stores are the test's own"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::Registry;
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use run_v2::default_run::DefaultRun;
use run_v2::domain::RunClient;
use test_dir::TestDir;
use worker_ports::Clock;

use super::Facts;

struct TestClock {
    now: tokio::sync::watch::Sender<Duration>,
}

impl Clock for TestClock {
    fn now(&self) -> worker_rules::At {
        worker_rules::At::from_unix(*self.now.borrow())
    }

    fn sleep_until(&self, at: worker_rules::At) -> futures::future::BoxFuture<'_, ()> {
        let mut now = self.now.subscribe();
        Box::pin(async move {
            while *now.borrow_and_update() < at.since_epoch() {
                if now.changed().await.is_err() {
                    return;
                }
            }
        })
    }
}

/// The store that refuses a fact `refusals` times, and then takes it.
async fn busy_until(tries: &AtomicUsize, refusals: usize) -> Result<(), String> {
    match tries.fetch_add(1, Ordering::SeqCst) < refusals {
        true => Err("busy".to_owned()),
        false => Ok(()),
    }
}

async fn facts(name: &str) -> (TestDir, Arc<Facts>, Arc<TestClock>) {
    let dir = TestDir::new(name);
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("run.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    registry
        .with(run_v2::adapters::Run(DefaultRun::default()))
        .expect("registered");
    let app = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app"),
    );
    let clock = Arc::new(TestClock {
        now: tokio::sync::watch::channel(Duration::from_secs(1_000)).0,
    });
    let facts = Arc::new(Facts::new(
        RunClient::new(app),
        "call-1.1",
        true,
        clock.clone(),
    ));
    (dir, facts, clock)
}

/// Moves the clock on until `task` is done: whatever it waits for on the clock comes.
async fn passing<T>(clock: &TestClock, task: tokio::task::JoinHandle<T>) -> T {
    while !task.is_finished() {
        clock.now.send_modify(|now| *now += Duration::from_secs(1));
        tokio::task::yield_now().await;
    }
    task.await.expect("joined")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_the_store_refuses_is_told_again_until_it_is_taken() {
    let (_dir, facts, clock) = facts("facts-again").await;
    let tries = Arc::new(AtomicUsize::new(0));
    let told = {
        let (facts, tries) = (Arc::clone(&facts), Arc::clone(&tries));
        tokio::spawn(async move { facts.until_taken(|| busy_until(&tries, 3)).await })
    };
    assert!(passing(&clock, told).await.is_ok());
    assert_eq!(tries.load(Ordering::SeqCst), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_waits_to_be_taken_holds_back_those_after_it() {
    let (_dir, facts, clock) = facts("facts-order").await;
    let seen: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let first_tries = Arc::new(AtomicUsize::new(0));
    let first = {
        let (facts, seen, tries) = (
            Arc::clone(&facts),
            Arc::clone(&seen),
            Arc::clone(&first_tries),
        );
        tokio::spawn(async move {
            facts
                .until_taken(|| {
                    seen.lock().unwrap().push("first");
                    busy_until(&tries, 2)
                })
                .await
        })
    };
    // The first is there before the second is told.
    while first_tries.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    let second = {
        let (facts, seen) = (Arc::clone(&facts), Arc::clone(&seen));
        tokio::spawn(async move {
            facts
                .until_taken(|| {
                    seen.lock().unwrap().push("second");
                    async { Ok(()) }
                })
                .await
        })
    };
    assert!(passing(&clock, first).await.is_ok());
    assert!(passing(&clock, second).await.is_ok());
    assert_eq!(*seen.lock().unwrap(), ["first", "first", "first", "second"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn facts_that_are_closed_are_given_up() {
    let (_dir, facts, clock) = facts("facts-closed").await;
    let told = {
        let facts = Arc::clone(&facts);
        tokio::spawn(async move { facts.until_taken(|| async { Err("busy".to_owned()) }).await })
    };
    facts.close();
    assert!(passing(&clock, told).await.is_err());
}

fn launch_of(run: &str) -> words_v2::domain::Launch {
    use words_v2::domain::{Kind, Launch, Opening, Piece, Place, StartWhy, Waits};
    Launch {
        run: run.to_owned(),
        why: StartWhy::First,
        conversation: String::new(),
        request: String::new(),
        guidance: vec![Piece {
            name: "house#naming".to_owned(),
            id: "n1".to_owned(),
            text: "in the start".to_owned(),
            files: Vec::new(),
        }],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: "claude".to_owned(),
        model: "m".to_owned(),
        effort: "e".to_owned(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        project_gave: vec![],
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        opening: Opening {
            name: "call-1".to_owned(),
            worker: String::new(),
            kind: Kind::OneOff,
            role: "scribe".to_owned(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/work".to_owned(),
            directory: "/work".to_owned(),
            own_directory: true,
            branch: String::new(),
        },
    }
}

fn changed() -> super::GuidanceAsk {
    super::GuidanceAsk {
        call: "c1".to_owned(),
        mid_turn: false,
        blocks: vec![words_v2::domain::Piece {
            name: "house#naming".to_owned(),
            id: "n2".to_owned(),
            text: "NAMING TWO".to_owned(),
            files: Vec::new(),
        }],
        out: Vec::new(),
        room: 10_000,
    }
}

/// RUN-LIFE-001: what a hook is answered with is what the run recorded for its call. The runner that was killed after the record and before
/// the answer has the hook repeat its call to the runner that comes after it, which answers with the same words; a later call is told
/// nothing, since it was told once.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_is_answered_with_what_the_run_recorded_for_its_call_also_when_it_repeats_it_to_another_process(
) {
    use angzarr_embedded::markup::AggregateRoot as _;
    let dir = TestDir::new("facts-guidance");
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("run.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    registry
        .with(run_v2::adapters::Run(DefaultRun::default()))
        .expect("registered");
    let app = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app"),
    );
    let clock = Arc::new(TestClock {
        now: tokio::sync::watch::channel(Duration::from_secs(1_000)).0,
    });
    let run = "call-1.1";
    let facts = || Facts::new(RunClient::new(Arc::clone(&app)), run, true, clock.clone());
    let root = run_v2::domain::RunRoot::of(angzarr_embedded::v1::Uuid::from_bytes(
        worker_rules::run_root(run),
    ));
    RunClient::new(Arc::clone(&app))
        .begin_run(root)
        .launch(launch_of(run))
        .took_over(run_v2::domain::TookOver::default())
        .send(angzarr_embedded::v1::Uuid::from_bytes([7; 16]))
        .await
        .expect("begun");
    let first = facts();
    first
        .prepared(vec![], vec![], crate::Holds::default())
        .await
        .expect("prepared");
    worker_ports::RunRecord::tell(
        &first,
        worker_ports::Seen::AgentStarted {
            conversation: worker_ports::ConversationId::from("c"),
            process: worker_ports::Process {
                pid: 7,
                started: "t".to_owned(),
                place: String::new(),
            },
            empty: false,
        },
    )
    .await
    .expect("started");
    let within = Duration::from_secs(5);
    let told = first
        .guidance_asked(changed(), within)
        .await
        .expect("asked");
    let words = told.expect("something was due");
    assert!(
        words.starts_with(
            "[ctxloom] Every earlier text of the guidance block \"house#naming\" no longer holds."
        ),
        "{words}"
    );
    assert!(words.contains("NAMING TWO"));
    // The same call again, at once, and from a runner that came after the kill: the same words.
    assert_eq!(
        first
            .guidance_asked(changed(), within)
            .await
            .expect("asked"),
        Some(words.clone())
    );
    assert_eq!(
        facts()
            .guidance_asked(changed(), within)
            .await
            .expect("asked"),
        Some(words)
    );
    // Another call finds nothing due: the agent was told once.
    let again = super::GuidanceAsk {
        call: "c2".to_owned(),
        ..changed()
    };
    assert_eq!(
        first.guidance_asked(again, within).await.expect("asked"),
        None
    );
}
