//! Says in the daemon's log a lock held past [`HOLD_LIMIT`]: which lock, which
//! thread holds it, for how long, and when it is let go. A deadlock or a
//! hold across a blocked await is otherwise silent: the stack of a wedged
//! thread shows it parked, not what it holds.
//!
//! The judgement is [`HoldWatch::look`], over the holds
//! `held_projection::holding` lists; the health thread makes the look.

use std::time::Duration;

use held_projection::holding::Hold;

/// How long a lock may be held before it is said. A read model's lock and
/// the round state are held for microseconds; a start-up fold may take a
/// while, but not one book's fold for this long.
pub const HOLD_LIMIT: Duration = Duration::from_secs(5);

/// What has been said of the long holds seen so far.
#[derive(Default)]
pub struct HoldWatch {
    /// The holds said, while they last.
    said: Vec<(u64, &'static str)>,
}

impl HoldWatch {
    /// Take in the holds over the limit now; say each new one and each that
    /// has ended.
    pub fn look(&mut self, over: Vec<Hold>, note: &mut dyn FnMut(&str)) {
        for (id, what) in &self.said {
            if !over.iter().any(|hold| hold.id == *id) {
                note(&format!("lock {what} is no longer held past its limit"));
            }
        }
        self.said
            .retain(|(id, _)| over.iter().any(|hold| hold.id == *id));
        for hold in over {
            if self.said.iter().all(|(id, _)| *id != hold.id) {
                note(&format!(
                    "lock {} held too long: {}s by {}",
                    hold.what,
                    hold.held_for.as_secs(),
                    hold.thread
                ));
                self.said.push((hold.id, hold.what));
            }
        }
    }
}

#[cfg(test)]
#[path = "hold_watch.test.rs"]
mod tests;
