use std::time::Duration;

use worker_rules::{At, Patience};

/// What a watched program is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Start it now.
    Now,
    /// It ended or did not start; the next try is at this moment.
    At(At),
    /// It runs; nothing is due.
    Running,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Down,
    Running { since: At },
    Waiting { until: At },
}

/// The decisions about one program that is kept for ever: when to start it again. Nothing reads a clock; the
/// moments come in, so a test moves them. It never gives up: `Patience::give_up_after` is not read.
#[derive(Clone, Debug)]
pub struct Watch {
    patience: Patience,
    well: Duration,
    tries: u32,
    state: State,
}

impl Watch {
    /// `well` is how long a run must last for the next crash to count as the first of a new run of crashes.
    pub fn new(patience: Patience, well: Duration) -> Watch {
        Watch {
            patience,
            well,
            tries: 0,
            state: State::Down,
        }
    }

    pub fn due(&self, now: At) -> Due {
        match self.state {
            State::Down => Due::Now,
            State::Running { .. } => Due::Running,
            State::Waiting { until } if now >= until => Due::Now,
            State::Waiting { until } => Due::At(until),
        }
    }

    /// The program runs from `at` (started by us, or found alive and taken over).
    pub fn running(&mut self, at: At) {
        self.state = State::Running { since: at };
    }

    /// The program that ran ended at `at`, unasked; the moment it is started again.
    pub fn ended(&mut self, at: At) -> At {
        if let State::Running { since } = self.state {
            let ran = at.since_epoch().saturating_sub(since.since_epoch());
            if ran >= self.well {
                self.tries = 0;
            }
        }
        self.wait_from(at)
    }

    /// The program could not be started at `at`: a crash that ran no time.
    pub fn not_started(&mut self, at: At) -> At {
        self.wait_from(at)
    }

    fn wait_from(&mut self, at: At) -> At {
        self.tries = self.tries.saturating_add(1);
        let until = at.checked_add(self.patience.wait(self.tries)).unwrap_or(at);
        self.state = State::Waiting { until };
        until
    }
}

#[cfg(test)]
#[path = "watch.test.rs"]
mod tests;
