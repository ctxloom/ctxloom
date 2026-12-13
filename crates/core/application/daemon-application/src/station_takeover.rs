//! The human's explicit takeover of a site's station, and the read that
//! tells whether one is needed (`ctxloom station takeover` and `status`).
//!
//! A takeover is the one way past a station that is hung but still renewing:
//! the aggregate ends the old attachment only inside a new attach
//! (`AttachStation`), so the takeover is a launch whose attach carries the
//! human's `take_over`. It is the USER's alone: no run's or site's
//! allowlist carries it. The order is the one rule 3 asks for:
//!
//! 1. a request the site's attachment already names (`StationAttached.request`)
//!    is DONE: it is answered from the site and nothing is recorded or started,
//!    whatever its flags would now be (a retry sends the first one's);
//! 2. refuse while the holder renews and no `force` was given;
//! 3. record a fresh bootstrap, keyed by its digest, BEFORE the attach and the
//!    spawn;
//! 4. attach, the request on the command (or on the evidence the holder is
//!    silent, which needs no force), and record the attach key's digest;
//! 5. start the process.
//!
//! What is idempotent is the attachment, not a fact of the takeover's own: a
//! takeover cut short before its attach left nothing that says the request took
//! effect, so its retry carries it out, and one cut short after the attach is
//! answered from the site. The attach key is a secret only the first attempt
//! held, so a process the first attempt did not start is not started by the
//! retry: the attachment lapses unrenewed and a new request takes the site.
//!
//! The process is handed the attach key in the file a launch hands its
//! bootstrap in: the station that reads an attach key where it expected a
//! bootstrap is the holder admission's (S7).

use std::sync::Arc;
use std::time::Duration;

use run_ports::{Edge, TokenSource};
use station::{StationCredentialKind, StationKind, StationRejection};
use station_index::{StationIndexes, StationRow};

use crate::station_attach::{fact_book, station_holder, AttachError, Presented, StationAttach};
use crate::{Liveness, StationHosts};

/// What a site's attachment is, as the daemon sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct SiteStatus {
    pub site: String,
    /// The index's row; none for a site nothing ever attached to.
    pub row: Option<StationRow>,
    /// How long ago the holder of the row's epoch last renewed, to this
    /// daemon; none for one it has not heard since it started.
    pub heard_ago: Option<Duration>,
    /// The holder is silent past its time, to this daemon: a lapse, or a
    /// restart that has heard no one, is due to be recorded.
    pub silent: bool,
}

/// `site`'s attachment: the index's row and what the liveness says of its
/// holder.
pub fn site_status(stations: &StationIndexes, liveness: &Liveness, site: &str) -> SiteStatus {
    let row = stations.index().site(site);
    let (heard_ago, silent) = match row.as_ref().filter(|row| row.live) {
        Some(row) => {
            let holder = station_holder(site, row.epoch);
            (
                liveness.heard_ago(site, &holder),
                liveness.is_silent(site, &holder, row.ttl_seconds),
            )
        }
        None => (None, false),
    };
    SiteStatus {
        site: site.to_string(),
        row,
        heard_ago,
        silent,
    }
}

/// What a takeover came to.
#[derive(Debug, PartialEq, Eq)]
pub enum TakenOver {
    /// The station was attached at `epoch` and its process started; `ended` is
    /// the epoch of the holder it replaced, if any.
    Started {
        epoch: u32,
        pid: u32,
        ended: Option<u32>,
    },
    /// This request took effect before: nothing was done again. The site as it is now.
    Duplicate { epoch: u32, attached: bool },
}

/// Why a takeover did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum TakeOverError {
    /// A station holds the site at `epoch` and renews: the human may force it.
    Held { epoch: u32 },
    /// The site is retired: nothing attaches to it again.
    Retired,
    /// The station aggregate refused it, whole.
    Refused(StationRejection),
    /// A step failed.
    Failed(String),
}

/// The takeover.
pub struct TakeOver<E: Edge, H: StationHosts> {
    edge: Arc<E>,
    stations: StationIndexes,
    liveness: Arc<Liveness>,
    keys: Arc<dyn TokenSource>,
    hosts: H,
    /// How long the attachment a takeover makes lasts without a renewal.
    ttl_seconds: u32,
    attach: StationAttach<E>,
}

impl<E: Edge, H: StationHosts> TakeOver<E, H> {
    /// The takeover over the daemon's edge, station index and liveness;
    /// `started` is when this daemon started, on the store's clock (the fence
    /// on a holder found silent).
    pub fn new(
        edge: Arc<E>,
        stations: StationIndexes,
        liveness: Arc<Liveness>,
        keys: Arc<dyn TokenSource>,
        hosts: H,
        ttl_seconds: u32,
        started: Option<angzarr_embedded::Timestamp>,
    ) -> TakeOver<E, H> {
        let attach = StationAttach::new(
            Arc::clone(&edge),
            stations.clone(),
            Arc::clone(&liveness),
            Arc::clone(&keys),
            started,
        );
        TakeOver {
            edge,
            stations,
            liveness,
            keys,
            hosts,
            ttl_seconds,
            attach,
        }
    }

    /// Take `site`'s attachment for a new station, for the request `request`.
    /// A holder that renews is taken from only when `force`; one silent past
    /// its time and the daemon's start is replaced without it.
    pub async fn take_over(
        &self,
        site: &str,
        force: bool,
        request: &str,
    ) -> Result<TakenOver, TakeOverError> {
        let status = site_status(&self.stations, &self.liveness, site);
        let row = status.row;
        if row.as_ref().is_some_and(|row| row.retired) {
            return Err(TakeOverError::Retired);
        }
        if let Some(row) = row.as_ref().filter(|row| row.attach_request == request) {
            return Ok(TakenOver::Duplicate {
                epoch: row.epoch,
                attached: row.live,
            });
        }
        let holder = row.as_ref().filter(|row| row.live).map(|row| row.epoch);
        if let Some(epoch) = holder.filter(|_| !force && !status.silent) {
            return Err(TakeOverError::Held { epoch });
        }
        let bootstrap = self.keys.mint();
        let digest = bootstrap.digest().as_bytes().to_vec();
        self.edge
            .handle(fact_book(
                site,
                station::RecordStationCredential {
                    site: site.to_string(),
                    kind: StationCredentialKind::Bootstrap,
                    digest: digest.clone(),
                },
                station::bootstrap_key(site, row.as_ref().map_or(1, |row| row.epoch + 1), &digest),
            ))
            .await
            .map_err(|failure| {
                TakeOverError::Failed(format!("its bootstrap was not recorded: {failure:?}"))
            })?;
        let attached = self
            .attach
            .exchange(Presented {
                site,
                bootstrap: &bootstrap,
                ttl_seconds: self.ttl_seconds,
                kind: row
                    .as_ref()
                    .and_then(|row| row.kind)
                    .unwrap_or(StationKind::Host),
                parent: row.as_ref().map_or("", |row| row.parent.as_str()),
                take_over: force && holder.is_some(),
                request,
            })
            .await
            .map_err(|error| match error {
                AttachError::Refused(StationRejection::StationHeld { epoch }) => {
                    TakeOverError::Held { epoch }
                }
                AttachError::Refused(rejection) => TakeOverError::Refused(rejection),
                AttachError::Failed(why) => TakeOverError::Failed(why),
            })?;
        let pid = self
            .hosts
            .start(site, &attached.attach_key)
            .map_err(TakeOverError::Failed)?;
        Ok(TakenOver::Started {
            epoch: attached.epoch,
            pid,
            ended: holder,
        })
    }
}

#[cfg(test)]
#[path = "station_takeover.test.rs"]
mod tests;
