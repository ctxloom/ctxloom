//! Says in the daemon's log a lock held past [`HOLD_LIMIT`]: which lock, which
//! thread holds it and on which side (tokio names async workers and
//! blocking-pool threads alike), for how long, and when it is let go. A deadlock or a
//! hold across a blocked await is otherwise silent: the stack of a wedged
//! thread shows it parked, not what it holds.
//!
//! The judgement is [`HoldWatch::look`], over the holds
//! `held_projection::holding` lists; the health thread makes the look.

use std::time::{Duration, Instant};

use held_projection::holding::Hold;

/// How long a lock may be held before it is said. A read model's lock and
/// the round state are held for microseconds; a start-up fold may take a
/// while, but not one book's fold for this long.
pub const HOLD_LIMIT: Duration = Duration::from_secs(5);

/// What the watcher knows of the holds: when it first saw each, and which it
/// has said.
#[derive(Default)]
pub struct HoldWatch {
    /// Each live hold seen, when first seen, and whether it was said.
    seen: Vec<(Hold, Instant, bool)>,
}

impl HoldWatch {
    /// Take in the holds live at `now`: say each that has been seen for more
    /// than [`HOLD_LIMIT`], once, and each said one that has ended. The age
    /// is from the first look that saw the hold, so it undercounts by up to
    /// a look.
    pub fn look(&mut self, live: Vec<Hold>, now: Instant, note: &mut dyn FnMut(&str)) {
        for (hold, _, said) in &self.seen {
            if *said && !live.iter().any(|l| l.id == hold.id) {
                note(&format!(
                    "lock {} is no longer held past its limit",
                    hold.what
                ));
            }
        }
        self.seen
            .retain(|(hold, _, _)| live.iter().any(|l| l.id == hold.id));
        for hold in live {
            if !self.seen.iter().any(|(seen, _, _)| seen.id == hold.id) {
                self.seen.push((hold, now, false));
            }
        }
        for (hold, since, said) in &mut self.seen {
            let held_for = now.saturating_duration_since(*since);
            if !*said && held_for > HOLD_LIMIT {
                note(&format!(
                    "lock {} held too long: {}s by {} {}",
                    hold.what,
                    held_for.as_secs(),
                    hold.thread,
                    hold.side
                ));
                *said = true;
            }
        }
    }
}

#[cfg(test)]
#[path = "hold_watch.test.rs"]
mod tests;
