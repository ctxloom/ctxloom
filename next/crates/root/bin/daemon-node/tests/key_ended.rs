//! A key made for a run that ended between the look at its record and the making of the key goes again: nothing reads it, and nothing
//! else would take it back until the next start of the daemon.

mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::*;
use worker_ports::{DoorError, RunDoor};

type Shop = angzarr_embedded_host::App<Arc<angzarr_store_sqlite::SqliteStore>>;

/// The keys, with one thing done to the run just before its key is made: its end is recorded (and its reaction waited for), as if the
/// run had ended between the reactor's look and its key.
struct EndsTheRunFirst {
    inner: Arc<runner_door::RunDoorKeys>,
    shop: Arc<Mutex<Option<Arc<Shop>>>>,
    armed: Arc<Mutex<Option<String>>>,
}

impl RunDoor for EndsTheRunFirst {
    fn ensure_key(&self, worker: &str, run: &str) -> Result<(), DoorError> {
        let armed = self
            .armed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let shop = self
            .shop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let (Some(armed), Some(shop)) = (armed, shop) {
            if armed == run {
                *self.armed.lock().unwrap_or_else(PoisonError::into_inner) = None;
                let (worker, run) = (worker.to_owned(), run.to_owned());
                // On a thread and runtime of its own: the reactor that calls this is on the daemon's.
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime")
                        .block_on(async move {
                            let told = worker::domain::WorkerClient::new(Arc::clone(&shop))
                                .record_run_ended(daemon_app::shop::root(&worker))
                                .run(run.as_str())
                                .ending(words::domain::Ending::Killed)
                                .code(0)
                                .signal(9)
                                .at(angzarr_embedded::Timestamp::UNIX_EPOCH)
                                .limit_until(angzarr_embedded::Timestamp::UNIX_EPOCH)
                                .detail("")
                                .send("ended-in-between", Duration::from_secs(10))
                                .await;
                            assert!(told.is_ok(), "{told:?}");
                            // The reaction to the end (which takes a key that is there: none yet) is done before the key is made.
                            let _ =
                                tokio::time::timeout(Duration::from_secs(5), shop.quiet()).await;
                        });
                })
                .join()
                .expect("the end is recorded");
            }
        }
        self.inner.ensure_key(worker, run)
    }

    fn revoke(&self, run: &str) {
        self.inner.revoke(run);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_made_for_a_run_that_ended_in_between_goes_again() {
    let mut world = World::new("key-ended-between");
    // The names are given in an order, so that the run that is to end is known before it is wished.
    world.names = Arc::new(ScriptedNames(vec![
        "amber-quiet-heron",
        "brisk-copper-moth",
    ]));
    let shop: Arc<Mutex<Option<Arc<Shop>>>> = Arc::default();
    let armed: Arc<Mutex<Option<String>>> = Arc::default();
    let kept: Arc<Mutex<Option<Arc<runner_door::RunDoorKeys>>>> = Arc::default();
    *world.wrap_door.lock().unwrap() = Some(Box::new({
        let (shop, armed, kept) = (shop.clone(), armed.clone(), kept.clone());
        move |inner| {
            *kept.lock().unwrap() = Some(Arc::clone(&inner));
            Arc::new(EndsTheRunFirst {
                inner,
                shop: shop.clone(),
                armed: armed.clone(),
            })
        }
    }));
    let node = world.start().await;
    *shop.lock().unwrap() = Some(Arc::clone(&node.daemon().app));
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    assert_eq!(boss, "amber-quiet-heron");
    // The child's first run is wished next: its end is recorded just before its key is made.
    *armed.lock().unwrap() = Some("brisk-copper-moth.1".to_owned());
    let child = open_child(&world, &boss, "c1", "dev").await;
    assert_eq!(child, "brisk-copper-moth");
    let app = Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let door = kept.lock().unwrap().clone().expect("the keys");
    let held: Vec<String> = door.runs().into_iter().map(|(_, run)| run).collect();
    assert!(
        !held.contains(&"brisk-copper-moth.1".to_owned()),
        "the key of a run that ended is kept: {held:?}"
    );
    node.shutdown().await;
}
