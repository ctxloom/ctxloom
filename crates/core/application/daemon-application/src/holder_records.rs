//! The holder records a [`runs_application::HolderGate`] reads, from the
//! store: a run is [`StoreRunRecords`]' own record, as before; a site is
//! folded from its station stream (`station::apply`, as the aggregate and
//! the station index fold it), so a gate built after a restart admits what
//! the earlier one did. The stream holds the credential digests the station
//! index does not keep, and the kind of the last attach.
//!
//! A site's attach key is issued by the attachment itself
//! ([`crate::StationAttach::exchange`], which also fences the old epoch), so
//! an issue through these records is refused for a site.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::{event_page, Cover};
use angzarr_embedded::Payload;
use run_ports::{Edge, HolderId, HolderKind, TokenDigest};
use runs_application::{
    HolderPrincipal, HolderRecord, HolderRecords, Issued, RunPrincipal, RunRecords, SiteKind,
    SitePrincipal, StoreRunRecords,
};
use station::{apply, Station, StationEvent, StationKind};

use crate::BoxFuture;

/// The holder records of the store `edge` writes and reads.
pub struct StoreHolderRecords<E: Edge> {
    edge: Arc<E>,
    runs: StoreRunRecords<E>,
    /// Each site's station stream as far as it has been folded: a live
    /// stream's every call reads only what the stream gained since.
    folded: Mutex<BTreeMap<String, Folded>>,
}

/// One station stream folded up to, and not including, `next`.
#[derive(Clone, Default)]
struct Folded {
    next: u64,
    state: Station,
    kind: Option<StationKind>,
}

impl<E: Edge + 'static> StoreHolderRecords<E> {
    pub fn new(edge: Arc<E>) -> StoreHolderRecords<E> {
        StoreHolderRecords {
            runs: StoreRunRecords::new(Arc::clone(&edge)),
            edge,
            folded: Mutex::default(),
        }
    }

    async fn run(&self, root: &str) -> Option<HolderRecord> {
        let record = self.runs.record(root).await?;
        Some(HolderRecord {
            principal: HolderPrincipal::Run(RunPrincipal {
                facts: record.facts,
                delegation_limit: record.delegation_limit,
                footprint: record.footprint,
                // A run records no site yet, so no station fronts it; an
                // ended run has no record at all.
                fronted_by: None,
                live: true,
            }),
            urls: record.fact_urls,
            bootstrap: record.bootstrap,
            attach: record.attach,
        })
    }

    async fn site(&self, site: &str) -> Option<HolderRecord> {
        let cover = Cover {
            domain: station::STATION_DOMAIN.to_string(),
            root: Some(station::station_root(site)),
            edition: None,
        };
        let mut held = self
            .folded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(site)
            .cloned()
            .unwrap_or_default();
        // A stream the store purged and recreated has fewer events than were
        // folded: what was held is of the old one, and the new is folded
        // from its start.
        if self.edge.head(&cover).await.ok()? < held.next {
            held = Folded::default();
        }
        let pages = self.edge.events(&cover, held.next).await.ok()?;
        for page in &pages {
            held.next = page.sequence + 1;
            let Some(event_page::Body::Event(any)) = &page.body else {
                continue;
            };
            let Ok(event) = StationEvent::from_any(any) else {
                continue;
            };
            if let StationEvent::StationAttached(attached) = &event {
                held.kind = Some(attached.kind);
            }
            let recorded = page.meta.as_ref().and_then(|meta| meta.recorded_at);
            apply(&mut held.state, &event, recorded);
        }
        let (state, kind) = (held.state.clone(), held.kind.unwrap_or(StationKind::Host));
        self.folded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(site.to_string(), held);
        if state.site.is_empty() || state.retired {
            return None;
        }
        // A spent bootstrap admits nothing: its digest is replaced by the
        // digest of no token.
        let bootstrap = match state.bootstrap_unspent() {
            true => TokenDigest::from_slice(&state.bootstrap_digest)?,
            false => TokenDigest::from_slice(&[0; station::DIGEST_LEN])?,
        };
        let attach = state
            .attached
            .then(|| TokenDigest::from_slice(&state.attach_digest))
            .flatten();
        Some(HolderRecord {
            principal: HolderPrincipal::Site(SitePrincipal {
                site: state.site.clone(),
                kind: match kind {
                    StationKind::Container => SiteKind::Container,
                    StationKind::Remote => SiteKind::Remote,
                    _ => SiteKind::Host,
                },
                epoch: state.epoch,
                // Which trees a site's station writes facts on is not
                // recorded yet.
                trees: Vec::new(),
            }),
            urls: Vec::new(),
            bootstrap,
            attach,
        })
    }
}

impl<E: Edge + 'static> HolderRecords for StoreHolderRecords<E> {
    fn record<'a>(&'a self, holder: &'a HolderId) -> BoxFuture<'a, Option<HolderRecord>> {
        Box::pin(async move {
            match holder.kind {
                HolderKind::Run => self.run(&holder.root).await,
                HolderKind::Site => self.site(&holder.root).await,
            }
        })
    }

    fn issue<'a>(&'a self, holder: &'a HolderId, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move {
            match holder.kind {
                HolderKind::Run => self.runs.issue(&holder.root, digest).await,
                HolderKind::Site => Issued::Already,
            }
        })
    }
}

#[cfg(test)]
#[path = "holder_records.test.rs"]
mod tests;
