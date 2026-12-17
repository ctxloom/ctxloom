//! The station index: a read model a projector folds from the station
//! streams, one row per site (`stations/{site}`): whether a station holds the
//! attachment now, and the kind and parent the attach carried.
//!
//! `live` is what the RECORD says: attached, and not released, revoked or
//! retired since. A station killed outright leaves its attachment recorded
//! until its release is (the daemon's dropped connection records it) or the
//! next station attaches; which process IS the site's station is the site's
//! lock, not this row.
//!
//! It is HELD in memory, like `trust-index`: registered in the daemon's
//! kernel on the projector port and caught up from the store ([`caught_up`]). Started over a
//! projection of its own ([`StationIndexes::stored`]) it keeps each station stream as a row
//! written with the fold that changed it, restores them at a start and resumes its catch-up from
//! the stored marks, so nothing refolds from sequence 0.

mod stored;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler, Timestamp};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection, ProjectionError, Shape};
use station::{apply, Station, StationEvent, StationKind, STATION_DOMAIN};

/// A site's attachment, as its stream says it.
#[derive(Clone, Debug, PartialEq)]
pub struct StationRow {
    pub site: String,
    /// A station holds the attachment now, as recorded.
    pub live: bool,
    /// The site ended: nothing attaches again.
    pub retired: bool,
    /// What the last attach said the site is (none before any), and its parent site.
    pub kind: Option<StationKind>,
    pub parent: String,
    /// When the last attach was recorded.
    pub attached_at: Option<Timestamp>,
}

/// One stream's fold: the aggregate's own state plus what only the index
/// keeps (the attach's kind, parent and instant).
#[derive(Clone, Debug, Default)]
struct Folded {
    state: Station,
    kind: Option<StationKind>,
    parent: String,
    attached_at: Option<Timestamp>,
}

impl Folded {
    fn row(&self) -> StationRow {
        StationRow {
            site: self.state.site.clone(),
            live: self.state.attached,
            retired: self.state.retired,
            kind: self.kind,
            parent: self.parent.clone(),
            attached_at: self.attached_at,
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
    /// The streams folded since their rows were last committed.
    dirty: BTreeSet<Vec<u8>>,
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
        if book.cover.as_ref().map(|c| c.aggregate.as_str()) != Some(STATION_DOMAIN) {
            return Ok(());
        }
        let root = root_of(book.cover.as_ref());
        if !book.pages.is_empty() {
            self.dirty.insert(root.clone());
        }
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
            }
            apply(&mut folded.state, &event);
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
}

impl Model for StationIndex {
    const NAME: &'static str = "station-index";
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn row_changes(&self) -> Vec<Op> {
        stored::changes(self)
    }

    fn rows_saved(&mut self) {
        self.dirty.clear();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        stored::restore(self, docs)
    }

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
    /// The index kept in `store`: restored from its rows, its catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<StationIndexes, ProjectionError> {
        Held::stored(fill, store).map(StationIndexes)
    }

    /// Where a catch-up of the index resumes: its stored marks; none when held in memory.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the last commit to the projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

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

    /// The read model keeps its own position when it keeps a projection of its own.
    fn keeper(&self) -> Option<&dyn angzarr_embedded::angzarr_router::router::PositionKeeper> {
        self.0.keeper()
    }
}

/// `model` caught up from a store: its catch-up, sharing its fold.
pub fn caught_up(model: StationIndexes) -> CatchUp<StationIndexes> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the station index reads the station domain")
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<StationIndex as Model>::NAME)
}

/// The domains the index folds.
pub const SOURCES: [&str; 1] = [STATION_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
