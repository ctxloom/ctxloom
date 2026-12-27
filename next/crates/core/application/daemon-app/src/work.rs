//! The work that the reactors start and the facts that come of it. A reactor only starts: it hands the work to a task and
//! returns, so that a call that angzarr gives up after thirty seconds is never held by a slow lock, a slow kill or a slow git.
//! What came of the work arrives as a fact of the seat.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use seat::domain::SeatClient;
use seat::words::Ending as RunEnding;
use seat_ports::{At, SeatName};
use seat_rules::run_root;

use crate::facts::SeatFacts;
use crate::ports::Outside;
use crate::shop::{cover, events, Handle, LIMIT};

/// The seat's name, from the id of one of its runs: what comes before the number.
pub fn seat_of(run: &str) -> &str {
    run.rsplit_once('.').map_or(run, |(seat, _)| seat)
}

/// The moment that a fact says, as the application's own type.
pub fn stamp(at: At) -> Timestamp {
    Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(Timestamp::MAX)
}

/// The root of a run's stream.
pub fn run_uuid(run: &str) -> Uuid {
    Uuid::from_bytes(run_root(run))
}

/// What the reactors share: the application (once it has started), the outside world, and which runs this process already
/// started or watches, so that a second delivery of the same event does the work once.
#[derive(Clone)]
pub struct Work {
    pub handle: Handle,
    pub outside: Outside,
    started: Arc<Mutex<BTreeSet<String>>>,
    /// Only one worktree is made or given back at a time: the reactor that gives it back and the command that asks what became
    /// of it never run git on one folder together.
    trees: Arc<tokio::sync::Mutex<()>>,
    /// Counts the runs that ended, so that a wait for one is told.
    ended: Arc<tokio::sync::watch::Sender<u64>>,
    watched: Arc<Mutex<BTreeSet<String>>>,
}

impl Work {
    pub fn new(handle: Handle, outside: Outside) -> Work {
        Work {
            handle,
            outside,
            started: Arc::default(),
            trees: Arc::default(),
            ended: Arc::new(tokio::sync::watch::channel(0).0),
            watched: Arc::default(),
        }
    }

    /// The facts of a seat's stream, read now.
    pub async fn facts(&self, seat: &str) -> Option<SeatFacts> {
        let shop = self.handle.shop()?;
        let events = events(&shop, &cover(seat)).await;
        Some(SeatFacts::of(&events))
    }

    /// Says that this run is being started by this process; false when it already was.
    pub fn first_start(&self, run: &str) -> bool {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_owned())
    }

    /// Says that this run's runner is being watched; false when it already was.
    pub fn first_watch(&self, run: &str) -> bool {
        self.watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_owned())
    }

    pub fn unwatch(&self, run: &str) {
        self.watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
    }

    /// What a stop is given to be confirmed in: the setting, or ten seconds when the settings cannot be read.
    pub fn stop_wait(&self) -> Duration {
        self.outside
            .config
            .times()
            .map_or(Duration::from_secs(10), |t| t.stop_wait)
    }

    /// Tells the seat that its runner is gone and reported no end: an end like any other, as a loss. The seat decides what it
    /// is, and ignores it when the run's end was recorded meanwhile.
    pub async fn runner_gone(&self, run: &str) {
        let Some(shop) = self.handle.shop() else {
            return;
        };
        let seat = seat_of(run);
        let sent = SeatClient::new(shop)
            .record_runner_gone(crate::shop::root(seat))
            .run(run)
            .at(stamp(self.outside.clock.now()))
            .send(&format!("gone-{run}"), LIMIT)
            .await;
        // A fact that the application could not take is told again by whoever asks again; nothing here can do more.
        drop(sent);
    }

    /// The run's end, said as a fact: for a start that failed.
    pub fn could_not_start(&self, run: &str) -> seat::domain::RecordRunEnded {
        seat::domain::RecordRunEnded {
            run: run.to_owned(),
            ending: RunEnding::CouldNotStart,
            code: 0,
            signal: 0,
            at: stamp(self.outside.clock.now()),
            limit_until: Timestamp::UNIX_EPOCH,
        }
    }

    /// A run ended: whoever waits for one is told.
    pub fn note_end(&self) {
        self.ended.send_modify(|n| *n += 1);
    }

    /// Tells when a run ends. Subscribe first, look at the state second, and wait third: an end in between is not missed.
    pub fn ends(&self) -> tokio::sync::watch::Receiver<u64> {
        self.ended.subscribe()
    }

    /// Gives a seat's worktree back, or keeps it; asked again, it answers the same.
    pub async fn close_tree(
        &self,
        site: tree_ports::SeatSite,
    ) -> Result<tree_ports::Closed, tree_ports::TreeError> {
        let _one = self.trees.lock().await;
        let trees = self.outside.trees.clone();
        tokio::task::spawn_blocking(move || trees.close(&site))
            .await
            .unwrap_or_else(|e| {
                Err(tree_ports::TreeError::Git {
                    operation: "close".to_owned(),
                    why: e.to_string(),
                })
            })
    }

    pub fn name(seat: &str) -> SeatName {
        SeatName::from(seat)
    }
}
