//! A run's lease: the claim of the holder of a run (its launcher, then its
//! runner) that it is alive. The facts that change its state are recorded: a
//! take and a lapse (`RecordRunLost`'s `LeaseLapsed` cause, which the daemon's
//! liveness watch records for a holder it has not heard from within the
//! lease's time, and which ends the run for runner loss, or orphaned when no
//! runner was started; [`LEASE_EXPIRED`] is the end's detail). That a holder
//! is still alive is not a fact: it is the daemon's in-memory liveness, and no
//! event holds it. Every holder's lease lapses alike, a daemon's too (it holds
//! the run of a process that can die). A lapse is fenced ([`Lease::lapse_due`]): recorded before the
//! lease's expiry or before the recording daemon's start plus the lease's
//! time, it records nothing. Nothing probes a lock, a process or a file.
//!
//! - [`Lease`], the folded claim: its holder, its time and the instant its
//!   take was recorded plus its time.

use angzarr_embedded::Timestamp;

/// What a turn still open when its run's lease lapsed is failed with.
pub const LOST_TURN: &str = "its host was lost while the turn was in flight";

/// The detail of the `RunEnded` a lapsed lease records.
pub const LEASE_EXPIRED: &str = "lease expired";

/// The folded lease of a run: none until one was taken.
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

impl Lease {
    /// The earliest instant a lapse of this lease may be recorded: the later
    /// of its expiry and the daemon's start plus its time. A restarted daemon
    /// has heard no renewal, so it gives every holder a full time from its
    /// own start; `daemon_started` absent leaves the expiry alone. None when
    /// neither bound is known.
    pub fn lapse_due(&self, daemon_started: Option<Timestamp>) -> Option<Timestamp> {
        let after_start = daemon_started.map(|at| lease_expires(at, self.ttl_seconds));
        [self.expires, after_start]
            .into_iter()
            .flatten()
            .max_by_key(|at| (at.seconds, at.nanos))
    }
}

impl crate::RecordRunLost {
    /// A started run whose owner is gone, owing again the messages `unfinished`.
    pub fn runner_lost(unfinished: Vec<crate::OwedMessage>) -> Self {
        Self {
            cause: crate::RecordRunLostCause::RunnerLost(crate::RunnerLost { unfinished }),
        }
    }

    /// A run owed a runner whose launcher died before starting one: it ends
    /// orphaned and concludes no turn.
    pub fn launch_orphaned() -> Self {
        Self {
            cause: crate::RecordRunLostCause::LaunchOrphaned(crate::LaunchOrphaned {}),
        }
    }

    /// The lapse of `holder`'s lease, as the daemon that started at
    /// `daemon_started` found it.
    pub fn lease_lapsed(holder: impl Into<String>, daemon_started: Option<Timestamp>) -> Self {
        Self {
            cause: crate::RecordRunLostCause::LeaseLapsed(crate::LeaseLapsed {
                holder: holder.into(),
                daemon_started,
            }),
        }
    }
}

#[cfg(test)]
#[path = "lease.test.rs"]
mod tests;
