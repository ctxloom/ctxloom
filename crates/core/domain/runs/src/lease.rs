//! A run's lease: the claim of the holder of a run (its launcher, then its
//! runner) that it is alive. The facts that change its state are recorded: a
//! take, a release, and a lapse (`RecordLeaseLapsed`, which the daemon's
//! liveness watch records for a holder it has not heard from within the
//! lease's time, and which ends the run for runner loss, or orphaned when no
//! runner was started; [`LEASE_EXPIRED`] is the end's detail). That a holder
//! is still alive is not a fact: it is the daemon's in-memory liveness, and no
//! event holds it. A lease a daemon holds ([`DAEMON_HOLDERS`]) is never ended
//! by a lapse. Nothing probes a lock, a process or a file.
//!
//! - [`Lease`], the folded claim: its holder, its time and the instant its
//!   take was recorded plus its time.
//! - [`DeliverToRuns`], the scheduler's delivery policy for the runs
//!   (`scheduler::delivery!`): an alarm an earlier store armed for a lease
//!   still reaches its run, which ends nothing.

use angzarr_embedded::Timestamp;

use crate::RunAggregate;

/// What the holder of a lease a daemon holds is named with (`daemon:<pid>`).
pub const DAEMON_HOLDERS: &str = "daemon:";

/// What a turn still open when its run's lease lapsed is failed with.
pub const LOST_TURN: &str = "its host was lost while the turn was in flight";

/// The detail of the `RunEnded` a lapsed lease records.
pub const LEASE_EXPIRED: &str = "lease expired";

/// The folded lease of a run: none until one was taken, none after it was
/// released.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lease {
    /// Who holds it, as the holder named itself.
    pub holder: String,
    /// How long it lasts from its take.
    pub ttl_seconds: u32,
    /// The instant its take was recorded plus its time, if that page was
    /// recorded.
    pub expires: Option<Timestamp>,
}

/// When a lease recorded at `recorded` for `ttl_seconds` runs out.
pub fn lease_expires(recorded: Timestamp, ttl_seconds: u32) -> Timestamp {
    Timestamp {
        seconds: recorded.seconds + i64::from(ttl_seconds),
        nanos: recorded.nanos,
    }
}

scheduler::delivery!(DeliverToRuns, RunAggregate);

#[cfg(test)]
#[path = "lease.test.rs"]
mod tests;
