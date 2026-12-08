//! The daemon's start, phase by phase: each said in its log as
//! `start-up: <phase> took <n> ms (<m> ms in all)`, so a slow start is read
//! from where its time went. One stopwatch from the start of `serve`, shared
//! by every place that says a phase (a clone is the same stopwatch).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The start's stopwatch.
#[derive(Clone)]
pub(crate) struct Phases {
    began: Instant,
    last: Arc<Mutex<Duration>>,
}

impl Phases {
    /// A stopwatch begun now, on the process's monotonic clock.
    pub(crate) fn begin() -> Phases {
        Phases {
            began: Instant::now(),
            last: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    /// The line that says `phase` ended now, and the lap's start moved to now.
    pub(crate) fn lap(&self, phase: &str) -> String {
        self.lap_at(self.began.elapsed(), phase)
    }

    /// [`Phases::lap`] with the time since the start told: what a test sets.
    fn lap_at(&self, now: Duration, phase: &str) -> String {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let took = now.saturating_sub(*last);
        *last = now;
        format!(
            "start-up: {phase} took {} ms ({} ms in all)",
            took.as_millis(),
            now.as_millis()
        )
    }
}

#[cfg(test)]
#[path = "phases.test.rs"]
mod tests;
