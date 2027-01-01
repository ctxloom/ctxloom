//! angzarr's time as ctxloom has it: the moment that stamps an event is the one clock that ctxloom reads, so that what an event says, what
//! a deadline that the run was given says, and what an alarm waits on are the same time. Where ctxloom's clock is the machine's this is
//! no difference; a test moves it, and it stands at another day. The pauses and the steady count are the machine's: a retry is not held
//! until a test moves the clock.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::{BoxFuture, Time, Timestamp};
use angzarr_embedded_host::TokioTime;
use worker_ports::Clock;

use crate::timestamp;

/// [`Time`] whose `now` is ctxloom's clock.
pub struct Stamped {
    clock: Arc<dyn Clock>,
    own: TokioTime,
}

impl Stamped {
    pub fn new(clock: Arc<dyn Clock>) -> Stamped {
        Stamped {
            clock,
            own: TokioTime::new(),
        }
    }
}

impl Time for Stamped {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        self.own.sleep(after)
    }

    fn now(&self) -> Timestamp {
        timestamp(self.clock.now())
    }

    fn steady(&self) -> Duration {
        self.own.steady()
    }

    fn draw(&self) -> f64 {
        self.own.draw()
    }
}
