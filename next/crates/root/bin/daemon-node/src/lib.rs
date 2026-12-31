//! The daemon's composition: the new core (`new_core`), its worker door and inbox, the runners it starts and the files of a worker's
//! tree. angzarr's own time is the real one (a call's limit is over the moment a test's clock moves); the alarm clock runs on ctxloom's
//! (`worker_ports::Clock`), which is the machine's, or a test home's that a scenario moves.

pub mod held;
mod lock_watch;
pub mod names;
pub use lock_watch::START_GRACE;
pub mod new_core;
mod new_core_inbox;
mod new_core_stop;
pub mod runners;
pub mod tree_files;
mod worker_door;
pub use worker_door::IN_USE_WITHIN;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::{Time, Timestamp};
use worker_ports::{At, Clock};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// ctxloom's clock as angzarr's [`Time`]: the instant and the steady count are the clock's, and a sleep ends when the clock reaches
/// it, which a test moves by days at once. For the alarm clock only.
///
/// A sleep is `after` the alarm clock's last reading of `now`, not of the clock at the moment it begins: the alarm clock works out how
/// long it waits for an alarm from a reading, and a clock that is moved between the reading and the sleep (the alarm is set a moment
/// after the move) would otherwise be slept until a later moment than the alarm's, and nothing would look again until it moved again.
#[derive(Clone)]
pub struct ClockTime {
    clock: Arc<dyn Clock>,
    read: Arc<Mutex<Option<At>>>,
}

impl ClockTime {
    pub fn new(clock: Arc<dyn Clock>) -> ClockTime {
        ClockTime {
            clock,
            read: Arc::new(Mutex::new(None)),
        }
    }

    fn at(&self) -> Duration {
        self.clock.now().since_epoch()
    }
}

impl Time for ClockTime {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        let read = *self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let from = read.unwrap_or_else(|| self.clock.now());
        let until = from.checked_add(after).unwrap_or(from);
        self.clock.sleep_until(until)
    }

    fn now(&self) -> Timestamp {
        let now = self.clock.now();
        *self.read.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
        Timestamp::UNIX_EPOCH
            .checked_add(now.since_epoch())
            .unwrap_or(Timestamp::MAX)
    }

    fn steady(&self) -> Duration {
        self.at()
    }

    fn draw(&self) -> f64 {
        0.5
    }
}
