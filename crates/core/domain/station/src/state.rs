//! A site's station attachment, folded from its events.

use angzarr_embedded::Timestamp;

use crate::{StationCredentialKind, StationEvent};

/// The station domain's name: every station stream's `Cover.domain`.
pub const STATION_DOMAIN: &str = "station";

/// The length of a SHA-256 digest, the only credential record there is.
pub const DIGEST_LEN: usize = 32;

/// A site's attachment as its stream holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Station {
    /// The site's id, as the first event named it.
    pub site: String,
    /// The last attach's epoch; 0 before any.
    pub epoch: u32,
    /// A station holds the attachment at `epoch`.
    pub attached: bool,
    /// The attachment's time from the instant its attach was recorded.
    pub ttl_seconds: u32,
    /// That instant plus the time, while attached.
    pub expires: Option<Timestamp>,
    /// The bootstrap digest recorded, and whether an attach spent it.
    pub bootstrap_digest: Vec<u8>,
    pub bootstrap_spent: bool,
    /// The attach key's digest for `epoch`; empty before it is recorded and
    /// after it is revoked.
    pub attach_digest: Vec<u8>,
    /// The site ended: nothing attaches again.
    pub retired: bool,
}

impl Station {
    /// An unspent bootstrap is on record.
    pub fn bootstrap_unspent(&self) -> bool {
        !self.bootstrap_digest.is_empty() && !self.bootstrap_spent
    }

    /// The earliest instant a lapse of the attachment may be recorded: the
    /// later of its expiry and the daemon's start plus its time. A restarted
    /// daemon has heard no renewal, so it gives the holder a full time from
    /// its own start; `daemon_started` absent leaves the expiry alone. None
    /// when neither bound is known.
    pub fn lapse_due(&self, daemon_started: Option<Timestamp>) -> Option<Timestamp> {
        let after_start = daemon_started.map(|at| after(at, self.ttl_seconds));
        [self.expires, after_start]
            .into_iter()
            .flatten()
            .max_by_key(|at| (at.seconds, at.nanos))
    }
}

/// `at` plus `ttl_seconds`.
pub fn after(at: Timestamp, ttl_seconds: u32) -> Timestamp {
    Timestamp {
        seconds: at.seconds + i64::from(ttl_seconds),
        nanos: at.nanos,
    }
}

/// Fold `event`, recorded at `recorded_at` (its page's `EventMeta.recorded_at`),
/// into `state`: what the aggregate's appliers do, in one place, so a reader of
/// the stream folds as the aggregate does. Pure: the same state, event and
/// instant always give the same result.
pub fn apply(state: &mut Station, event: &StationEvent, recorded_at: Option<Timestamp>) {
    match event {
        StationEvent::StationAttached(attached) => {
            named(state, &attached.site);
            state.epoch = attached.epoch;
            state.attached = true;
            state.ttl_seconds = attached.ttl_seconds;
            state.expires = recorded_at.map(|at| after(at, attached.ttl_seconds));
            state.bootstrap_spent = true;
            state.attach_digest.clear();
        }
        StationEvent::StationTakenOver(taken) => named(state, &taken.site),
        StationEvent::StationLapsed(lapsed) => {
            named(state, &lapsed.site);
            state.attached = false;
        }
        StationEvent::StationReleased(released) => {
            named(state, &released.site);
            state.attached = false;
        }
        StationEvent::StationCredentialRevoked(revoked) => {
            named(state, &revoked.site);
            state.attached = false;
            state.attach_digest.clear();
        }
        StationEvent::StationCredentialIssued(issued) => {
            named(state, &issued.site);
            match issued.kind {
                StationCredentialKind::Bootstrap => {
                    state.bootstrap_digest = issued.digest.clone();
                    state.bootstrap_spent = false;
                }
                StationCredentialKind::Attach => state.attach_digest = issued.digest.clone(),
            }
        }
        StationEvent::StationRetired(retired) => {
            named(state, &retired.site);
            state.retired = true;
            state.attached = false;
        }
    }
}

fn named(state: &mut Station, site: &str) {
    if state.site.is_empty() {
        state.site = site.to_string();
    }
}
