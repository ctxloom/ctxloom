//! A station's attachment, from the daemon's side: the exchange that turns the
//! bootstrap a station was launched with into its attachment (the application
//! half the gate's holder admission (S7) calls), and the `LaunchStation`
//! effect that records a bootstrap and starts the process.
//!
//! Which process is a site's one station is not decided here: the station
//! takes an OS lock in the site's own filesystem before it attaches, and the
//! kernel frees it when the holder dies. So an attachment still recorded when
//! an attach arrives is the dead predecessor's, and the attach replaces it and
//! its attach key.

use std::sync::Arc;

use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, CommandBookExt, Failure, Rejected};
use run_ports::{Edge, Token, TokenSource};
use station::{StationCredentialKind, StationKind, StationRejection};
use station_index::StationIndexes;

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
    pub kind: StationKind,
    pub parent: &'a str,
}

/// What an attach gives back: the attach key whose digest the stream holds.
#[derive(Debug)]
pub struct Attached {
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
    keys: Arc<dyn TokenSource>,
}

impl<E: Edge> StationAttach<E> {
    pub fn new(edge: Arc<E>, keys: Arc<dyn TokenSource>) -> StationAttach<E> {
        StationAttach { edge, keys }
    }

    /// Attach the station that presents `presented`: AttachStation, then the
    /// attach key minted for it and its digest recorded.
    pub async fn exchange(&self, presented: Presented<'_>) -> Result<Attached, AttachError> {
        let site = presented.site;
        let attach = station::AttachStation {
            site: site.to_string(),
            proof: presented.bootstrap.digest().as_bytes().to_vec(),
            kind: presented.kind,
            parent: presented.parent.to_string(),
        };
        let book = CommandBook::command_of(cover_of(site), &station::StationCommand::from(attach));
        self.edge.handle(book).await.map_err(refused)?;
        let attach_key = self.keys.mint();
        let digest = attach_key.digest().as_bytes().to_vec();
        self.edge
            .handle(fact_book(
                site,
                station::RecordStationCredential {
                    site: site.to_string(),
                    kind: StationCredentialKind::Attach,
                    digest: digest.clone(),
                },
                station::attach_key(site, &digest),
            ))
            .await
            .map_err(refused)?;
        Ok(Attached { attach_key })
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
    /// Its process was started, with a bootstrap recorded.
    Started { pid: u32 },
    /// The site is retired: nothing attaches to it again.
    Retired,
}

/// The `LaunchStation` effect: a bootstrap recorded (replacing an unspent one
/// a launch that died left) and a station process started with it. The
/// process takes the site's lock before it attaches, so a launch while a
/// station holds the site starts a process that finds it held and exits; the
/// record is not asked, since it may still show a station that is dead. The
/// attach itself is the station's, by [`StationAttach::exchange`].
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
        if self
            .stations
            .index()
            .site(site)
            .is_some_and(|row| row.retired)
        {
            return Ok(Launched::Retired);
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
                station::bootstrap_key(site, &digest),
            ))
            .await
            .map_err(|failure| format!("its bootstrap was not recorded: {failure:?}"))?;
        let pid = self.hosts.start(site, &bootstrap)?;
        Ok(Launched::Started { pid })
    }
}

#[cfg(test)]
#[path = "station_attach.test.rs"]
mod tests;
