//! A runner whose daemon speaks a protocol that it cannot talk to. The daemon cannot speak to it from then on (what it would
//! send could be misread), so the runner ends its own run: at once when no turn runs, else when the turn has ended or the time that
//! the order gave it is over, whichever is first. The time is the runner's own, on ctxloom's clock, from the moment that it
//! learned: nothing of the daemon's is needed to keep it, which is the case. An upgrade is no crash: the run's end says so, the worker
//! goes on in a new run of the same conversation, and a person at a terminal is told how to resume.
//!
//! [inferred] The time is counted from the first moment the runner learned, and a second daemon of another version does not move it.
//! [inferred] A daemon that speaks the runner's protocol again before the run was ended takes the end back: nothing was lost.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use run::default_run::DefaultRun;
use run::domain::RunEvent;
use runner_wire::{compatible, spoken, RunnerAsks};
use tokio::sync::{watch, Notify};
use worker_ports::{At, Clock, RunId};

use super::store::Shop;

/// How often a runner asks its daemon which protocol it speaks, besides at each notice: a notice that was missed (the bus was away
/// as the daemon came) is not waited for. Real time, since it is the machine's and not ctxloom's own. [inferred]
pub const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What a runner has learned of its daemon, and how long a turn has to finish.
pub struct Upgrade {
    wait: Duration,
    /// When it learned that its daemon cannot be talked to; none while it can.
    since: Mutex<Option<At>>,
    changed: Notify,
}

impl Upgrade {
    pub fn new(wait: Duration) -> Arc<Upgrade> {
        Arc::new(Upgrade {
            wait,
            since: Mutex::new(None),
            changed: Notify::new(),
        })
    }

    fn since(&self) -> MutexGuard<'_, Option<At>> {
        self.since.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The daemon speaks `daemon`, as the runner learned it at `now`. True when this is what makes the run's end due: the first
    /// time it learns that the daemon cannot be talked to.
    pub fn learned(&self, daemon: u32, now: At) -> bool {
        let mut since = self.since();
        let started = match (compatible(spoken(), daemon), *since) {
            (false, None) => {
                *since = Some(now);
                true
            }
            (true, Some(_)) => {
                *since = None;
                false
            }
            _ => return false,
        };
        drop(since);
        self.changed.notify_one();
        started
    }

    /// When the run is to end whatever it is doing, if the daemon cannot be talked to.
    pub fn deadline(&self) -> Option<At> {
        (*self.since()).and_then(|since| since.checked_add(self.wait))
    }
}

/// Whether the run is to be ended now: the daemon cannot be talked to (`deadline` is set), and no turn runs or the time is over.
pub fn due(deadline: Option<At>, now: At, in_a_turn: bool) -> bool {
    deadline.is_some_and(|deadline| !in_a_turn || now >= deadline)
}

/// Whether the run is in a turn, by its own record.
pub async fn in_a_turn(app: &Shop, run: &RunId) -> bool {
    let events = super::life::events(app, run).await;
    DefaultRun::folded(
        events
            .into_iter()
            .filter(|e| !matches!(e, RunEvent::RunOver(_))),
    )
    .in_a_turn()
}

/// Ends the run when it is time: returns when `end` has been called, which is told whether a turn was running.
pub async fn keep(
    upgrade: Arc<Upgrade>,
    clock: Arc<dyn Clock>,
    app: Arc<Shop>,
    run: RunId,
    mut told: watch::Receiver<u64>,
    end: impl Fn(bool) -> BoxFuture<'static, ()>,
) {
    loop {
        let Some(deadline) = upgrade.deadline() else {
            upgrade.changed.notified().await;
            continue;
        };
        let turn = in_a_turn(&app, &run).await;
        if due(Some(deadline), clock.now(), turn) {
            // `turn`: the time was over with a turn that still ran, which is cut as a crash would cut it.
            end(turn).await;
            return;
        }
        tokio::select! {
            () = clock.sleep_until(deadline) => {}
            _ = told.changed() => {}
            () = upgrade.changed.notified() => {}
        }
    }
}

/// Asks the daemon which protocol it speaks, now and then, and at each notice that it serves; what it learns it tells `upgrade`.
/// `reached` is called once the run's end is due, for a test to take hold of that moment.
pub async fn look(
    upgrade: Arc<Upgrade>,
    clock: Arc<dyn Clock>,
    asks: Arc<dyn RunnerAsks>,
    mut hearing: super::notices::Listener,
    reached: impl Fn(),
) {
    loop {
        let noticed = tokio::time::timeout(LOOK_EVERY, hearing.next()).await;
        let daemon = match noticed {
            Ok(Some(notice)) => Some(notice.protocol),
            Ok(None) => return,
            Err(_) => asks.daemon_protocol().await.ok(),
        };
        if let Some(daemon) = daemon {
            if upgrade.learned(daemon, clock.now()) {
                reached();
            }
        }
    }
}

#[cfg(test)]
#[path = "upgrade.test.rs"]
mod tests;
