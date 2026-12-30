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

async fn facts(name: &str) -> (TestDir, Arc<Facts>, Arc<TestClock>) {
    let dir = TestDir::new(name);
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("run.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    run_v2::register_run(&mut registry, DefaultRun::default).expect("registered");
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
        tokio::spawn(async move {
            facts
                .until_taken(|| {
                    let n = tries.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if n < 3 {
                            Err("busy".to_owned())
                        } else {
                            Ok(())
                        }
                    }
                })
                .await
        })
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
                    let n = tries.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if n < 2 {
                            Err("busy".to_owned())
                        } else {
                            Ok(())
                        }
                    }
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
