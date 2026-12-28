use std::time::Duration;

use crate::At;

/// Growing waits between a child's restarts, and when to give up. Nothing here reads a clock: the
/// moments come in as arguments, so a test moves them and a clock that goes backwards is only a smaller `now`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// The wait before the first new start; each next one is twice the one before.
    pub first: Duration,
    /// No wait is longer than this. The owner's default is 5 minutes.
    pub longest: Duration,
    /// Counted from the first crash of a run of crashes. The owner's default is 24 hours.
    pub give_up_after: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Start again at this moment, which is before the give-up time.
    TryAt(At),
    /// The give-up time is `at`: give up when the clock reaches it (at once if it has), and not before.
    GiveUp { at: At },
}

impl Default for Patience {
    /// [inferred] first wait 5 seconds; the owner's two numbers are `longest` and `give_up_after`.
    fn default() -> Self {
        Self {
            first: Duration::from_secs(5),
            longest: Duration::from_secs(300),
            give_up_after: Duration::from_secs(24 * 3600),
        }
    }
}

impl Patience {
    /// The wait after the `tries`-th crash in a row (1 is the first): `first`, doubled each time, never over `longest`.
    pub fn wait(&self, tries: u32) -> Duration {
        let doublings = tries.saturating_sub(1).min(31);
        self.first.saturating_mul(1 << doublings).min(self.longest)
    }

    /// When a child that first crashed at `first_crash` is given up; `None` if that moment cannot be formed.
    pub fn deadline(&self, first_crash: At) -> Option<At> {
        first_crash.checked_add(self.give_up_after)
    }

    /// What follows the `tries`-th crash, seen at `now`. Given up from the set time on and not before: a try that would
    /// fall at or after it is no try, and the answer names the set time. A `now` before `first_crash` (a clock that went
    /// back) is not a reason to give up.
    pub fn after(&self, first_crash: At, tries: u32, now: At) -> Next {
        let try_at = now.checked_add(self.wait(tries)).unwrap_or(now);
        match self.deadline(first_crash) {
            Some(at) if now >= at || try_at >= at => Next::GiveUp { at },
            _ => Next::TryAt(try_at),
        }
    }
}

#[cfg(test)]
#[path = "patience.test.rs"]
mod tests;
