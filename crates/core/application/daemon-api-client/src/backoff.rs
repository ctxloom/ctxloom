//! How long a client of the daemon waits between looks for it: the one
//! policy of every reach (a command's, the hooks', a frontend's reconnect
//! loop, the MCP server's wake). The delay starts short, doubles, and stops
//! at a cap; a connection made restarts it, so a daemon that comes and goes
//! is looked for quickly each time it goes. The delays are computed from the
//! longest a client waits in all ([`Backoff::for_deadline`]).

use std::time::Duration;

/// How long a client that waits for a daemon of its own accord waits in all,
/// from when it began, unless it is told another (a hook's own bound is
/// shorter, and is its own).
pub const DEFAULT_WAIT: Duration = Duration::from_secs(5 * 60);

/// How long a connect-only client (run inside a session) waits in all for a
/// daemon's supervisor to restart a daemon, unless it is told another
/// (owner, 2026-12-10): the same variable as every client's sets it.
pub const CHILD_DEFAULT_WAIT: Duration = Duration::from_secs(15 * 60);

/// How many first delays a wait of `max` holds: the first delay is `max`
/// over this, so five minutes is 50 ms.
const FIRSTS_IN_WAIT: u32 = 6000;

/// How many caps a wait of `max` holds: the longest delay is `max` over
/// this, so five minutes is 2 s.
const CAPS_IN_WAIT: u32 = 150;

/// How many notes' worth of waiting a wait of `max` holds: the client says
/// what it waits for after `max` over this, so five minutes is 1 s.
const NOTES_IN_WAIT: u32 = 300;

/// The shortest first delay: a wait of a few milliseconds is not asked to
/// look more often than a millisecond.
const LEAST_FIRST: Duration = Duration::from_millis(1);

/// How long into a wait of `max` the client says on stderr what it is
/// waiting for.
pub fn note_after(max: Duration) -> Duration {
    max / NOTES_IN_WAIT
}

/// The delays of one wait: [`next_delay`](Backoff::next_delay) yields them in
/// turn, [`restart`](Backoff::restart) begins them again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    first: Duration,
    cap: Duration,
    next: Duration,
}

impl Backoff {
    /// Delays from `first`, doubling, none longer than `cap`.
    pub const fn new(first: Duration, cap: Duration) -> Backoff {
        Backoff {
            first,
            cap,
            next: first,
        }
    }

    /// The one policy every client keeps, computed from the longest it waits
    /// in all, `max`: a first delay of a six-thousandth of it (at least a
    /// millisecond) doubling to a hundred-and-fiftieth of it, so five minutes
    /// is 50 ms doubling to 2 s.
    pub fn for_deadline(max: Duration) -> Backoff {
        let cap = (max / CAPS_IN_WAIT).max(LEAST_FIRST);
        let first = (max / FIRSTS_IN_WAIT).max(LEAST_FIRST).min(cap);
        Backoff::new(first, cap)
    }

    /// The delay to wait now; the one after it is twice as long, up to the cap.
    pub fn next_delay(&mut self) -> Duration {
        let now = self.next.min(self.cap);
        self.next = now.saturating_mul(2).min(self.cap);
        now
    }

    /// Begin again from the first delay: a connection was made.
    pub fn restart(&mut self) {
        self.next = self.first;
    }
}

#[cfg(test)]
#[path = "backoff.test.rs"]
mod tests;
