//! A station's attachment, from the daemon's side: the exchange that turns the
//! bootstrap a station was launched with into its attachment (the application
//! half the gate's holder admission (S7) calls), and the `LaunchStation`
//! effect that records a bootstrap and starts the process.
//!
//! The station aggregate reads no projection (rule 5): what it decides on is
//! its own state and the evidence this puts on the command, read from the
//! station index and the daemon's liveness and start.

use std::sync::Arc;

use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, CommandBookExt, Failure, Rejected, Timestamp};
use run_ports::{Edge, Token, TokenSource};
use station::{StationCredentialKind, StationKind, StationRejection};
use station_index::StationIndexes;

use crate::Liveness;

/// The holder name a station's attachment is kept alive under.
pub fn station_holder(site: &str, epoch: u32) -> String {
    format!("station:{site}:{epoch}")
}

fn cover_of(site: &str) -> Cover {
    Cover {
        domain: station::STATION_DOMAIN.to_string(),
        root: Some(station::station_root(site)),
        edition: None,
    }
}

/// A fact on the site's station stream under `key`.
pub(crate) fn fact_book(
    site: &str,
    fact: impl angzarr_embedded::markup::DomainMessage,
    key: String,
) -> CommandBook {
    CommandBook {
        cover: Some(cover_of(site)),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&fact.to_wire()).expect("a wire message encodes")),
                origin: Some(FactOrigin {
                    external_id: key,
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

/// What a station presents to attach: the site, the bootstrap it was launched
/// with, and what it says it is.
pub struct Presented<'a> {
    pub site: &'a str,
    pub bootstrap: &'a Token,
    pub ttl_seconds: u32,
    pub kind: StationKind,
    pub parent: &'a str,
    /// The human's explicit takeover: the holder is ended in the same decision as
    /// this attach, live or not. Only the takeover sets it; a station's own attach
    /// never does.
    pub take_over: bool,
    /// The request this attach answers: a takeover's own id, recorded on the attachment so
    /// the same request seen again is known done; empty for a station's own attach.
    pub request: &'a str,
}

/// What an attach gives back: its epoch, and the attach key whose digest the
/// stream holds.
#[derive(Debug)]
pub struct Attached {
    pub epoch: u32,
    pub attach_key: Token,
}

/// Why an attach did not happen.
#[derive(Debug, PartialEq)]
pub enum AttachError {
    /// The station aggregate refused it, whole.
    Refused(StationRejection),
    /// The kernel failed.
    Failed(String),
}

/// The exchange of a bootstrap for an attachment.
pub struct StationAttach<E: Edge> {
    edge: Arc<E>,
    stations: StationIndexes,
    liveness: Arc<Liveness>,
    keys: Arc<dyn TokenSource>,
    /// When this daemon started, on the store's clock: the fence on a holder
    /// found silent.
    started: Option<Timestamp>,
}

impl<E: Edge> StationAttach<E> {
    pub fn new(
        edge: Arc<E>,
        stations: StationIndexes,
        liveness: Arc<Liveness>,
        keys: Arc<dyn TokenSource>,
        started: Option<Timestamp>,
    ) -> StationAttach<E> {
        StationAttach {
            edge,
            stations,
            liveness,
            keys,
            started,
        }
    }

    /// Attach the station that presents `presented`: AttachStation with the
    /// evidence the daemon holds (the epoch its view is at, whether the
    /// holder it would replace is silent, the daemon's start), then the attach
    /// key minted for the epoch and its digest recorded.
    pub async fn exchange(&self, presented: Presented<'_>) -> Result<Attached, AttachError> {
        let site = presented.site;
        let row = self.stations.index().site(site);
        let (seen_epoch, ttl) = row
            .as_ref()
            .map_or((0, 0), |row| (row.epoch, row.ttl_seconds));
        let holder_silent = row.as_ref().is_some_and(|row| row.live)
            && self
                .liveness
                .is_silent(site, &station_holder(site, seen_epoch), ttl);
        let attach = station::AttachStation {
            site: site.to_string(),
            proof: presented.bootstrap.digest().as_bytes().to_vec(),
            ttl_seconds: presented.ttl_seconds,
            kind: presented.kind,
            parent: presented.parent.to_string(),
            seen_epoch,
            holder_silent,
            take_over: presented.take_over,
            daemon_started: holder_silent.then_some(self.started).flatten(),
            request: presented.request.to_string(),
        };
        // Silence without the daemon's start is refused by the aggregate: a
        // daemon that does not know its start leaves the holder held.
        let attach = station::AttachStation {
            holder_silent: attach.holder_silent && attach.daemon_started.is_some(),
            ..attach
        };
        let book = CommandBook::command_of(cover_of(site), &station::StationCommand::from(attach));
        self.edge.handle(book).await.map_err(refused)?;
        // The aggregate refuses unless the view was its epoch and attaches exactly one
        // above it, so this is the epoch it took; no read-back of an index that may lag.
        let epoch = seen_epoch + 1;
        let attach_key = self.keys.mint();
        self.edge
            .handle(fact_book(
                site,
                station::RecordStationCredential {
                    site: site.to_string(),
                    kind: StationCredentialKind::Attach,
                    digest: attach_key.digest().as_bytes().to_vec(),
                },
                format!("station:{site}:{epoch}:attach"),
            ))
            .await
            .map_err(refused)?;
        Ok(Attached { epoch, attach_key })
    }
}

/// The station's own rejection, whole, where the kernel refused with one of the
/// domain's refusals; any other failure as text.
fn refused(failure: Failure<Rejected>) -> AttachError {
    let ours = match &failure {
        Failure::Rejected(rejected) => rejected
            .rejection::<TypedRefusal>()
            .and_then(|typed| StationRejection::try_from(typed).ok()),
        _ => None,
    };
    match ours {
        Some(rejection) => AttachError::Refused(rejection),
        None => AttachError::Failed(format!("{failure:?}")),
    }
}

/// Starts the process of a station: given the bootstrap it attaches with, its
/// pid. The root's is `ctxloom station-process` spawned detached, its bootstrap in a
/// file only its user reads (as `ProcessHosts` does a runner's); a test's a
/// fake.
pub trait StationHosts: Send + Sync {
    fn start(&self, site: &str, bootstrap: &Token) -> Result<u32, String>;
}

/// What a launch came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Launched {
    /// Its process was started, with a bootstrap recorded for epoch `epoch`.
    Started { epoch: u32, pid: u32 },
    /// A station holds the site's attachment already: nothing was started.
    Held { epoch: u32 },
    /// The site is retired: nothing attaches to it again.
    Retired,
}

/// The `LaunchStation` effect: a site with no live attachment gets a bootstrap
/// recorded (replacing an unspent one a launch that died left) and a station
/// process started with it. The attach itself is the station's, by
/// [`StationAttach::exchange`].
pub struct LaunchStation<E: Edge, H: StationHosts> {
    edge: Arc<E>,
    stations: StationIndexes,
    keys: Arc<dyn TokenSource>,
    hosts: H,
}

impl<E: Edge, H: StationHosts> LaunchStation<E, H> {
    pub fn new(
        edge: Arc<E>,
        stations: StationIndexes,
        keys: Arc<dyn TokenSource>,
        hosts: H,
    ) -> LaunchStation<E, H> {
        LaunchStation {
            edge,
            stations,
            keys,
            hosts,
        }
    }

    pub async fn launch(&self, site: &str) -> Result<Launched, String> {
        let row = self.stations.index().site(site);
        if row.as_ref().is_some_and(|row| row.retired) {
            return Ok(Launched::Retired);
        }
        if let Some(row) = row.as_ref().filter(|row| row.live) {
            return Ok(Launched::Held { epoch: row.epoch });
        }
        let epoch = row.map_or(1, |row| row.epoch + 1);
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
                station::bootstrap_key(site, epoch, &digest),
            ))
            .await
            .map_err(|failure| format!("its bootstrap was not recorded: {failure:?}"))?;
        let pid = self.hosts.start(site, &bootstrap)?;
        Ok(Launched::Started { epoch, pid })
    }
}

#[cfg(test)]
#[path = "station_attach.test.rs"]
mod tests;
