//! A site's station attachment, folded from its events.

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
    /// A station holds the attachment.
    pub attached: bool,
    /// The bootstrap digest recorded, and whether an attach spent it.
    pub bootstrap_digest: Vec<u8>,
    pub bootstrap_spent: bool,
    /// The attach key's digest; empty before it is recorded and after it is
    /// revoked.
    pub attach_digest: Vec<u8>,
    /// The site ended: nothing attaches again.
    pub retired: bool,
}

impl Station {
    /// An unspent bootstrap is on record.
    pub fn bootstrap_unspent(&self) -> bool {
        !self.bootstrap_digest.is_empty() && !self.bootstrap_spent
    }
}

/// Fold `event` into `state`: what the aggregate's appliers do, in one place, so a reader of
/// the stream folds as the aggregate does. Pure: the same state and event always give the same
/// result.
pub fn apply(state: &mut Station, event: &StationEvent) {
    match event {
        StationEvent::StationAttached(attached) => {
            named(state, &attached.site);
            state.attached = true;
            state.bootstrap_spent = true;
            state.attach_digest.clear();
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
