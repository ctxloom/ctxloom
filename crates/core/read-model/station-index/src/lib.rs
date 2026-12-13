//! The station index: a read model a projector folds from the station
//! streams, one row per site (`stations/{site}`): the epoch of its last
//! attach, whether a station holds the attachment now, and the kind and
//! parent the attach carried. It is the `{site, epoch, live}` EVIDENCE a
//! command that needs a station carries (the station aggregate reads no
//! projection; the application handler reads this and puts the answer on the
//! command).
//!
//! `live` is what the RECORD says: attached, and not lapsed, released, taken
//! over or retired since. A holder gone silent whose lapse the daemon has not
//! recorded yet still reads live; the daemon's own liveness map is the
//! evidence for that (`holder_silent` on an attach).
//!
//! It is HELD in memory, like `trust-index`: registered in the daemon's
//! kernel on the projector port and caught up from the store ([`caught_up`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::angzarr_router::hpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler, Timestamp};
use held_projection::{Fill, Held, Lock, Model};
use station::{apply, Station, StationEvent, StationKind, STATION_DOMAIN};

/// A site's attachment, as its stream says it.
#[derive(Clone, Debug, PartialEq)]
pub struct StationRow {
    pub site: String,
    /// The epoch of the last attach; 0 before any.
    pub epoch: u32,
    /// A station holds the attachment now, as recorded.
    pub live: bool,
    /// The site ended: nothing attaches again.
    pub retired: bool,
    /// What the last attach said the site is (none before any), and its parent site.
    pub kind: Option<StationKind>,
    pub parent: String,
    /// The attachment's time to live.
    pub ttl_seconds: u32,
    /// When the last attach was recorded.
    pub attached_at: Option<Timestamp>,
    /// The request that made the last attach (the human's takeover names one); empty for a
    /// station's own.
    pub attach_request: String,
}

/// What a command that needs a station carries: the site, the epoch it read
/// and whether a station holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StationEvidence {
    pub site: String,
    pub epoch: u32,
    pub live: bool,
}

/// One stream's fold: the aggregate's own state plus what only the index
/// keeps (the attach's kind, parent and instant).
#[derive(Clone, Debug, Default)]
struct Folded {
    state: Station,
    kind: Option<StationKind>,
    parent: String,
    attached_at: Option<Timestamp>,
    request: String,
}

impl Folded {
    fn row(&self) -> StationRow {
        StationRow {
            site: self.state.site.clone(),
            epoch: self.state.epoch,
            live: self.state.attached,
            retired: self.state.retired,
            kind: self.kind,
            parent: self.parent.clone(),
            ttl_seconds: self.state.ttl_seconds,
            attached_at: self.attached_at,
            attach_request: self.request.clone(),
        }
    }
}

/// The station index.
#[derive(Default)]
pub struct StationIndex {
    /// Each station stream's fold, by its root.
    rows: BTreeMap<Vec<u8>, Folded>,
    /// Each site's stream root, so a lookup by site is no scan.
    roots: BTreeMap<String, Vec<u8>>,
}

fn root_of(cover: Option<&Cover>) -> Vec<u8> {
    cover
        .and_then(|cover| cover.root.as_ref())
        .map(|root| root.value.to_vec())
        .unwrap_or_default()
}

impl StationIndex {
    /// An empty index.
    pub fn new() -> StationIndex {
        StationIndex::default()
    }

    /// Fold `book`, one stream's events after the last projected of it. A
    /// tombstone (a purge's `StreamClosed`) closes the stream: it leaves the
    /// index. Another domain's book is none of its.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        if book.cover.as_ref().map(|c| c.domain.as_str()) != Some(STATION_DOMAIN) {
            return Ok(());
        }
        let root = root_of(book.cover.as_ref());
        for page in &book.pages {
            if tombstone::is(page) {
                self.rows.remove(&root);
                self.roots.retain(|_, held| *held != root);
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let recorded = page.meta.as_ref().and_then(|meta| meta.recorded_at);
            let event = StationEvent::from_any(event)?;
            let folded = self.rows.entry(root.clone()).or_default();
            if let StationEvent::StationAttached(attached) = &event {
                folded.kind = Some(attached.kind);
                folded.parent = attached.parent.clone();
                folded.attached_at = recorded;
                folded.request.clone_from(&attached.request);
            }
            apply(&mut folded.state, &event, recorded);
            if !folded.state.site.is_empty() {
                self.roots
                    .entry(folded.state.site.clone())
                    .or_insert_with(|| root.clone());
            }
        }
        Ok(())
    }

    /// The site `site`'s attachment, if any station ever attached to it or
    /// it was retired.
    pub fn site(&self, site: &str) -> Option<StationRow> {
        self.rows.get(self.roots.get(site)?).map(Folded::row)
    }

    /// The evidence a command that needs `site`'s station carries: epoch 0,
    /// not live, for a site nothing attached to.
    pub fn evidence(&self, site: &str) -> StationEvidence {
        match self.site(site) {
            Some(row) => StationEvidence {
                site: row.site,
                epoch: row.epoch,
                live: row.live,
            },
            None => StationEvidence {
                site: site.to_string(),
                epoch: 0,
                live: false,
            },
        }
    }

    /// The sites a station holds now, by id.
    pub fn live_sites(&self) -> Vec<StationRow> {
        let mut rows: Vec<StationRow> = self
            .rows
            .values()
            .map(Folded::row)
            .filter(|row| row.live)
            .collect();
        rows.sort_by(|a, b| a.site.cmp(&b.site));
        rows
    }
}

impl Model for StationIndex {
    const NAME: &'static str = "station-index";

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        StationIndex::project(self, book)
    }

    /// The index answers by site id; no stream has a view of it.
    fn view(&self, cover: &Cover) -> Option<Any> {
        let _ = cover;
        None
    }
}

/// The index on angzarr-embedded's projector port: every clone is the same
/// fold ([`Held`]), so one instance can be both a catch-up's and the
/// kernel's.
#[derive(Clone, Default)]
pub struct StationIndexes(Held<StationIndex>);

impl StationIndexes {
    /// An empty index whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> StationIndexes {
        StationIndexes(Held::new(Some(fill)))
    }

    /// The index, locked.
    pub fn index(&self) -> Lock<'_, StationIndex> {
        self.0.lock()
    }
}

impl held_projection::Behindness for StationIndexes {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for StationIndexes {
    fn name(&self) -> &str {
        self.0.name()
    }

    async fn dispatch(&self, request: &ProjectRequest) -> Result<ProjectResponse, CodedError> {
        self.0.dispatch(request).await
    }
}

/// `model` caught up from a store: its catch-up, sharing its fold.
pub fn caught_up(model: StationIndexes) -> CatchUp<StationIndexes> {
    CatchUp::new(&SOURCES, model).expect("the station index reads the station domain")
}

/// The domains the index folds.
pub const SOURCES: [&str; 1] = [STATION_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
