//! The session index: a read model a projector folds from a project's
//! session streams. It is purely derived, so it is no aggregate: it projects
//! every session stream in a project's store (the store is the collection),
//! holding every session there (a destroyed one's stream ends in a
//! tombstone, and so does it leave the index).
//!
//! - [`SessionIndex`] is the read model, folded one stream's book at a time
//!   ([`SessionIndex::project`]); [`SessionIndexes`] is it on
//!   angzarr-embedded's projector port, which a `CatchUp` catches up from
//!   the store ([`SessionIndex::catch_up`]), each stream handed what it is
//!   owed, from where the index is on it. The index keeps no cursor across
//!   streams: nothing numbers across streams.
//! - [`SessionRecord`] is what the store records of a session; [`View`]
//!   joins it with what only the outside knows (its state from its lock) and
//!   its title from its transcript, and is what `session list`, `search` and
//!   `show` render from.
//! - On the projector port it is a [`Held`] (S32): the same instance may be
//!   registered in the kernel, where a `HandleSync` naming `session-index` is
//!   answered the command's session as its resource message,
//!   `ctxloom.v1.Session`, named by its project's harp and its own
//!   (S42, S54: the index folds the projects' streams for their harps).
//! - A session's transcript (typed `LogEntry`s) is folded from its capture events
//!   too ([`SessionIndex::transcript`], [`Projection`]): no file holds it
//!   (owner ruling 87a), so a read, live or not, sees what was delivered.
//! - [`title_of`] is a session's title, [`Retention`] the rule that keeps its
//!   transcript, and [`stamp`] the instants as the rows show them.

pub mod conversation;
pub mod log;
mod retention;
pub mod stamp;
#[cfg(test)]
mod tally;
mod title;
mod view;

use std::collections::BTreeMap;
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::angzarr_router::hpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{
    Any, CatchUp, Domain, PageContext, Payload, PayloadError, ProjectorHandler, Timestamp,
};
use held_projection::{Fill, Held, Lock, Model};
use projects::{ProjectEvent, PROJECTS_DOMAIN};
use runs::{RunEvent, RUN_DOMAIN};
use sessions::{
    Child, Origin, Rotation, SessionAggregate, SessionEvent, SessionRef, SESSION_DOMAIN,
};

pub use log::Projection;
pub use pending_messages::PendingMessage;
pub use retention::{ended, Retained, Retention};
pub use title::{first_line_summary, title_of, TITLE_BYTES};
pub use view::{only_state, printed_bytes, Captured, State, View, NO_SUMMARY, STATES};

/// What the store records of one session, as its events fold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionRecord {
    /// The stable id: the stream's root, as a UUID.
    pub id: String,
    pub harp: String,
    pub project_id: String,
    pub project_dir: String,
    pub output_dir: String,
    pub engine: String,
    pub origin: Option<Origin>,
    /// The engine's own session key and transcript for the current binding.
    pub native_id: String,
    pub transcript_path: String,
    pub engine_version: String,
    /// Every binding displaced, oldest first.
    pub rotations: Vec<Rotation>,
    pub kept: bool,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    /// The highest incarnation the session owed: its runs are
    /// UUIDv5(session, 1..=incarnation) (a destroy purges each, ruling 94b).
    pub incarnation: u32,
    /// When its hooks last delivered something to its transcript: the newest
    /// capture event's instant (owner ruling 87a: its last activity).
    pub last_captured: Option<Timestamp>,
    /// The owner a child was minted for (D26); `None` for a top-level
    /// session.
    pub owner: Option<SessionRef>,
    /// Whether it is closed (K1).
    pub closed: bool,
    /// The children it holds as an owner (K2): the owner-to-children view,
    /// per owner stream.
    pub children: Vec<Child>,
    /// The title `session title` set (S55); empty when none is.
    pub title: String,
    /// Why its titler failed, when it did; empty when none did.
    pub title_failure: String,
    /// Its resource name, `projects/{project}/sessions/{session}` (slice 2
    /// B3); empty while its project has no harp.
    pub name: String,
    /// What its run was last planned to draw on (step 10c U13): none until
    /// one is recorded.
    pub loadout: Option<sessions::SessionLoadout>,
    /// What its context covers and what it is owed (step 10c U13
    /// rework): none until a loadout is recorded.
    pub context: Option<Handed>,
    /// Where its outbox stands, as its last outbox fact said (queued,
    /// draining or clear): none until one is recorded.
    pub outbox: Option<sessions::OutboxState>,
    /// How many times its engine's conversation was reset: the context
    /// epoch a hook's delivery of messages is keyed by.
    pub context_epoch: u32,
}

/// The context a session was handed and what it is owed since (step 10c
/// U13 rework, owner 2026-11-18: "the projection updates the worker
/// agents"): its loadout's, re-assemblies' and owed changes' events folded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handed {
    /// When its loadout was recorded: a tree it covers no position of is
    /// owed the changes recorded after it.
    pub loaded_at: Timestamp,
    /// Per tree, the last sequence its context covers.
    pub covered: BTreeMap<String, u64>,
    /// The changes owed past `covered`, in the order recorded, one per tree
    /// and sequence (bundles merged).
    pub owed: Vec<OwedChange>,
}

/// One library change a session is owed (`ContextOwed`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwedChange {
    pub tree: String,
    pub sequence: u64,
    /// The loadout's bundles (and `config`) it touched, sorted.
    pub bundles: Vec<String>,
    /// The paths of it the loadout draws on, sorted.
    pub paths: Vec<String>,
}

impl Handed {
    /// Whether a change of `tree` at `sequence`, recorded at `recorded`, is
    /// one this context has not been given: past its covered position on
    /// that tree, or, covering none there, recorded after its loadout.
    pub fn owes(&self, tree: &str, sequence: u64, recorded: Timestamp) -> bool {
        sessions::owes(
            self.covered.get(tree).copied(),
            self.loaded_at,
            sequence,
            recorded,
        )
    }

    /// The positions a delivery of everything owed now covers: each owed
    /// tree's latest sequence; empty when nothing is owed.
    pub fn owed_positions(&self) -> Vec<sessions::TreePosition> {
        let mut latest: BTreeMap<&str, u64> = BTreeMap::new();
        for owed in &self.owed {
            let at = latest.entry(owed.tree.as_str()).or_default();
            *at = (*at).max(owed.sequence);
        }
        latest
            .into_iter()
            .map(|(tree, sequence)| sessions::TreePosition {
                tree: tree.to_string(),
                sequence,
            })
            .collect()
    }

    /// Every path owed, with its tree, sorted, each once.
    pub fn owed_paths(&self) -> Vec<(String, String)> {
        let named: std::collections::BTreeSet<(String, String)> = self
            .owed
            .iter()
            .flat_map(|owed| {
                owed.paths
                    .iter()
                    .map(|path| (owed.tree.clone(), path.clone()))
            })
            .collect();
        named.into_iter().collect()
    }

    /// Every bundle owed, sorted, each once.
    pub fn owed_bundles(&self) -> Vec<String> {
        let named: std::collections::BTreeSet<&String> =
            self.owed.iter().flat_map(|owed| &owed.bundles).collect();
        named.into_iter().cloned().collect()
    }

    /// `positions` covered: each one's tree moved up to it, and every
    /// change owed at or below it given.
    fn cover(&mut self, positions: &[sessions::TreePosition]) {
        for position in positions {
            let at = self.covered.entry(position.tree.clone()).or_default();
            *at = (*at).max(position.sequence);
        }
        let covered = &self.covered;
        self.owed
            .retain(|owed| covered.get(&owed.tree).is_none_or(|at| owed.sequence > *at));
    }
}

/// A project as its stream says it (S54, and its registration, owner
/// 2026-11-12): its id, the harp it was named with, and the root and VCS
/// identity a daemon client registered it from (empty until registered).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRow {
    pub project_id: String,
    pub harp: String,
    pub root: String,
    pub git_common_dir: String,
    pub root_commit: String,
    /// The seal keys of the project seen, by id with their fingerprints
    /// (never a key), and the id of the current one: what a lost key is
    /// told by.
    pub seal_keys: std::collections::BTreeMap<String, String>,
    pub current_seal_key: String,
}

/// One session as a view of every session shows it, kept up to date as the
/// index folds: its record, its resource message and its project's harp. A
/// row carries no last capture ([`SessionRecord::last_captured`]): that moves
/// with every transcript line, and a row changes only when what a view shows
/// of the session does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionRow {
    pub record: SessionRecord,
    pub resource: daemon_proto::v1::Session,
    pub project_harp: Option<String>,
}

/// Every session's row, by its stable id: a snapshot, read without the
/// index's lock once taken.
pub type SessionRows = Arc<BTreeMap<String, Arc<SessionRow>>>;

/// One index of a project's sessions.
#[derive(Default)]
pub struct SessionIndex {
    /// Every session stream projected, by root: the session as its events
    /// leave it.
    streams: BTreeMap<Vec<u8>, SessionAggregate>,
    /// The root of each session's stream, by the stable id the root is
    /// rendered as: what finds a session by its id without rendering every
    /// root.
    roots: BTreeMap<String, Vec<u8>>,
    /// Each session's transcript (owner ruling 87a), by root: its folding
    /// and the text so far.
    transcripts: BTreeMap<Vec<u8>, Folded>,
    /// The session each run stream belongs to (the session its `RunEnqueued`
    /// names), by the run's root: what finds a run's transcript lines' session.
    run_sessions: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Each project's harp (S54), by its project stream's root: its id and
    /// the harp it was named with.
    projects: BTreeMap<Vec<u8>, ProjectRow>,
    /// Each session's last recorded loadout (step 10c U13), by root, and
    /// what its context covers and is owed.
    loadouts: BTreeMap<Vec<u8>, (sessions::SessionLoadout, Handed)>,
    /// Every session's row, rebuilt for the sessions a fold touched.
    rows: SessionRows,
    /// Moved each time a fold changes a row ([`Model::revision`]).
    revision: u64,
}

/// A session's transcript as folded so far.
struct Folded {
    projection: Projection,
    entries: Vec<daemon_proto::v1::LogEntry>,
    /// What `entries` print as ([`printed_bytes`]), kept as each arrives so a
    /// listing reads one number and no entry.
    printed: u64,
    /// The instant of the newest line.
    last: Option<Timestamp>,
    /// How many times the engine's conversation was reset (a clear, a
    /// compaction once finished): the context epoch a hook's delivery of
    /// messages is keyed by.
    epoch: u32,
}

impl SessionIndex {
    /// An empty index.
    pub fn new() -> SessionIndex {
        SessionIndex::default()
    }

    /// An empty index on the projector port, to catch up from a store.
    pub fn catch_up() -> CatchUp<SessionIndexes> {
        SessionIndex::caught_up(SessionIndexes::default())
    }

    /// `index` caught up from a store: its catch-up, sharing its fold (S32).
    pub fn caught_up(index: SessionIndexes) -> CatchUp<SessionIndexes> {
        CatchUp::new(&SOURCES, index)
            .expect("a session index reads the sessions, projects and runs")
    }

    /// The harp the project `project_id` was named with (S54), if it was.
    pub fn project_harp(&self, project_id: &str) -> Option<&str> {
        self.projects
            .values()
            .find(|row| row.project_id == project_id && !row.harp.is_empty())
            .map(|row| row.harp.as_str())
    }

    /// Every project, as its stream says it.
    pub fn projects(&self) -> Vec<ProjectRow> {
        self.projects.values().cloned().collect()
    }

    /// The project named `harp`, as its stream says it.
    pub fn project_named_by(&self, harp: &str) -> Option<ProjectRow> {
        self.projects.values().find(|row| row.harp == harp).cloned()
    }

    /// The project whose id is `project_id`, as its stream registered it.
    pub fn project_identified_by(&self, project_id: &str) -> Option<ProjectRow> {
        self.projects
            .values()
            .find(|row| row.project_id == project_id)
            .cloned()
    }

    /// Fold a project stream's `book`: the harp it names its project with,
    /// and its registration.
    fn project_named(&mut self, root: Vec<u8>, book: &EventBook) -> Result<(), PayloadError> {
        for page in &book.pages {
            if tombstone::is(page) {
                self.projects.remove(&root);
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let row = self.projects.entry(root.clone()).or_default();
            let mut state = projects::ProjectState {
                project_id: std::mem::take(&mut row.project_id),
                harp: std::mem::take(&mut row.harp),
                root: std::mem::take(&mut row.root),
                git_common_dir: std::mem::take(&mut row.git_common_dir),
                root_commit: std::mem::take(&mut row.root_commit),
                // The index keeps no removal (O2): the daemon reads them
                // from the project's stream.
                seal_keys: std::mem::take(&mut row.seal_keys),
                current_seal_key: std::mem::take(&mut row.current_seal_key),
                // Nor a move of its directories: the daemon's resolution
                // reads it from the project's stream.
                id_moved: false,
            };
            projects::fold_project(&mut state, ProjectEvent::from_any(event)?);
            *row = ProjectRow {
                project_id: state.project_id,
                harp: state.harp,
                root: state.root,
                git_common_dir: state.git_common_dir,
                root_commit: state.root_commit,
                seal_keys: state.seal_keys,
                current_seal_key: state.current_seal_key,
            };
        }
        Ok(())
    }

    /// Fold `book`, one session stream's events after the last projected of
    /// it, as the projector port hands it. A tombstone (a purge's
    /// `StreamClosed`) closes the stream: the session, its transcript and its
    /// loadout leave the index, and what follows starts afresh. An event the
    /// sessions domain cannot read folds nothing and is the fold's error.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = root(book.cover.as_ref());
        if book
            .cover
            .as_ref()
            .is_some_and(|c| c.domain == PROJECTS_DOMAIN)
        {
            let harps = |index: &SessionIndex| -> Vec<(String, String)> {
                index
                    .projects
                    .values()
                    .map(|row| (row.project_id.clone(), row.harp.clone()))
                    .collect()
            };
            let before = harps(self);
            self.project_named(root, book)?;
            if harps(self) != before {
                self.refresh_all();
            }
            return Ok(());
        }
        if book.cover.as_ref().is_some_and(|c| c.domain == RUN_DOMAIN) {
            return self.run_folded(&root, book);
        }
        if book.pages.is_empty() {
            return Ok(());
        }
        if !self.streams.contains_key(&root) {
            self.roots.insert(uuid_text(&root), root.clone());
        }
        let mut session = self.streams.remove(&root).unwrap_or_default();
        let mut closed = false;
        for page in &book.pages {
            if tombstone::is(page) {
                self.transcripts.remove(&root);
                self.run_sessions.retain(|_, session| *session != root);
                self.loadouts.remove(&root);
                session = SessionAggregate::default();
                closed = true;
                continue;
            }
            closed = false;
            // A framework meta-event is no session event: only a domain's
            // event is folded.
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let at = PageContext {
                cover: book.cover.as_ref(),
                sequence: page.sequence,
                meta: page.meta.as_ref(),
            };
            let event = SessionEvent::from_any(event)?;
            SessionAggregate::apply(&mut session, &event, &at);
            let recorded = page
                .meta
                .as_ref()
                .and_then(|meta| meta.recorded_at)
                .unwrap_or_default();
            self.handed(&root, &event, recorded);
        }
        let id = uuid_text(&root);
        if !closed {
            self.streams.insert(root, session);
        }
        self.refresh_session(&id);
        if closed {
            self.roots.remove(&id);
        }
        Ok(())
    }

    /// What `event`, recorded at `recorded` on the stream rooted at `root`,
    /// says of the context the session was handed (step 10c U13): a loadout
    /// is its plan's, a re-assembly is handed since.
    fn handed(&mut self, root: &[u8], event: &SessionEvent, recorded: Timestamp) {
        match event {
            // A loadout is a fresh assembly: owed only what is past it.
            SessionEvent::LoadoutRecorded(loadout) => {
                let mut handed = Handed {
                    loaded_at: recorded,
                    ..Handed::default()
                };
                handed.cover(&loadout.covered);
                self.loadouts
                    .insert(root.to_vec(), (loadout.loadout.clone(), handed));
            }
            SessionEvent::ContextOwed(owed) => {
                let Some((_, handed)) = self.loadouts.get_mut(root) else {
                    return;
                };
                if handed
                    .covered
                    .get(&owed.tree)
                    .is_some_and(|at| owed.sequence <= *at)
                {
                    return;
                }
                let known = handed
                    .owed
                    .iter_mut()
                    .find(|o| o.tree == owed.tree && o.sequence == owed.sequence);
                match known {
                    Some(known) => {
                        let mut bundles: std::collections::BTreeSet<String> =
                            known.bundles.drain(..).collect();
                        bundles.extend(owed.bundles.iter().cloned());
                        known.bundles = bundles.into_iter().collect();
                        let mut paths: std::collections::BTreeSet<String> =
                            known.paths.drain(..).collect();
                        paths.extend(owed.paths.iter().cloned());
                        known.paths = paths.into_iter().collect();
                    }
                    None => handed.owed.push(OwedChange {
                        tree: owed.tree.clone(),
                        sequence: owed.sequence,
                        bundles: owed.bundles.clone(),
                        paths: owed.paths.clone(),
                    }),
                }
            }
            SessionEvent::ContextRedelivered(redelivered) => {
                if let Some((_, handed)) = self.loadouts.get_mut(root) {
                    handed.cover(&redelivered.covered);
                }
            }
            _ => {}
        }
    }

    /// Fold `event`, page `sequence` of the stream rooted at `root` recorded
    /// at `recorded`, into the session's transcript.
    fn transcribe(
        &mut self,
        (session, run): (&[u8], &[u8]),
        sequence: u64,
        recorded: Timestamp,
        event: &RunEvent,
    ) {
        let folded = self
            .transcripts
            .entry(session.to_vec())
            .or_insert_with(|| Folded {
                projection: Projection::new(),
                entries: Vec::new(),
                printed: 0,
                last: None,
                epoch: 0,
            });
        if let Some(entry) = folded.projection.fold(run, sequence, recorded, event) {
            folded.last = Some(recorded);
            folded.printed += view::printed_len(&entry);
            folded.entries.push(entry);
            // A new context: a clear, and a compaction once finished (its
            // BEFORE leaves the context as it was).
            match event {
                RunEvent::ConversationCleared(_) => folded.epoch += 1,
                RunEvent::Compacted(compacted)
                    if compacted.phase == runs::CompactionPhase::After =>
                {
                    folded.epoch += 1;
                }
                _ => {}
            }
        }
    }

    /// Fold a run stream's `book`: the session it names is where its capture
    /// events go, as its first event says (`RunEnqueued`); the rest of its
    /// events are the run's own and change nothing here.
    fn run_folded(&mut self, run: &[u8], book: &EventBook) -> Result<(), PayloadError> {
        let mut touched = None;
        for page in &book.pages {
            if tombstone::is(page) {
                self.run_sessions.remove(run);
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let event = RunEvent::from_any(event)?;
            if let RunEvent::RunEnqueued(enqueued) = &event {
                if let Ok(session) = uuid::Uuid::parse_str(&enqueued.session) {
                    self.run_sessions
                        .insert(run.to_vec(), session.as_bytes().to_vec());
                }
                continue;
            }
            let Some(session) = self.run_sessions.get(run).cloned() else {
                continue;
            };
            let recorded = page
                .meta
                .as_ref()
                .and_then(|meta| meta.recorded_at)
                .unwrap_or_default();
            self.transcribe((&session, run), page.sequence, recorded, &event);
            touched = Some(session);
        }
        if let Some(session) = touched {
            self.refresh_session(&uuid_text(&session));
        }
        Ok(())
    }

    /// The record of the session folded from the stream rooted at `root`.
    fn record_of(&self, root: &[u8], session: &SessionAggregate) -> SessionRecord {
        let record = record_of(root, session);
        SessionRecord {
            last_captured: self.transcripts.get(root).and_then(|t| t.last),
            context_epoch: self.transcripts.get(root).map_or(0, |t| t.epoch),
            name: self.name_of(&record),
            loadout: self.loadouts.get(root).map(|(loadout, _)| loadout.clone()),
            context: self.loadouts.get(root).map(|(_, handed)| handed.clone()),
            ..record
        }
    }

    /// Every session's row, as the folds left them: a handle copied, so the
    /// index's lock is held for no work that grows with the sessions.
    pub fn rows(&self) -> SessionRows {
        Arc::clone(&self.rows)
    }

    /// The row the session with the stable id `id` derives to now; none
    /// once the index holds no such session.
    fn row_of(&self, id: &str) -> Option<SessionRow> {
        let root = self.roots.get(id)?;
        let session = self.streams.get(root)?;
        let record = self.record_of(root, session);
        // A stream holding only its launch (a hand-off's, before the mint) is
        // no session: it has no name.
        if record.harp.is_empty() {
            return None;
        }
        Some(SessionRow {
            resource: self.resource(&record),
            project_harp: self.project_harp(&record.project_id).map(str::to_string),
            record: SessionRecord {
                last_captured: None,
                ..record
            },
        })
    }

    /// Rebuild the row of the session `id`; the old row, and whether it
    /// changed.
    fn refresh_row(&mut self, id: &str) -> (Option<Arc<SessionRow>>, bool) {
        let old = self.rows.get(id).cloned();
        let new = self.row_of(id);
        let changed = old.as_deref() != new.as_ref();
        if changed {
            let rows = Arc::make_mut(&mut self.rows);
            match new {
                Some(row) => rows.insert(id.to_string(), Arc::new(row)),
                None => rows.remove(id),
            };
            self.revision += 1;
        }
        (old, changed)
    }

    /// Rebuild the row of the session `id`, a fold having touched its
    /// stream, and, where its name came or went or changed, the rows that
    /// name it: its owner's and its children's.
    fn refresh_session(&mut self, id: &str) {
        let (old, changed) = self.refresh_row(id);
        if !changed {
            return;
        }
        let new = self.rows.get(id).cloned();
        let name =
            |row: &Option<Arc<SessionRow>>| row.as_ref().map(|row| row.resource.name.clone());
        if name(&old) == name(&new) {
            return;
        }
        let mut naming: Vec<String> = Vec::new();
        for row in old.iter().chain(new.iter()) {
            naming.extend(row.record.owner.iter().map(|owner| owner.session.clone()));
            naming.extend(
                row.record
                    .children
                    .iter()
                    .filter_map(|child| child.session.as_ref())
                    .map(|child| child.session.clone()),
            );
        }
        naming.sort();
        naming.dedup();
        for other in naming.iter().filter(|other| *other != id) {
            self.refresh_row(other);
        }
    }

    /// Rebuild every row: what a project's harp names changed.
    fn refresh_all(&mut self) {
        let ids: Vec<String> = self.roots.keys().cloned().collect();
        for id in &ids {
            self.refresh_row(id);
        }
    }

    /// Every session, most recently started first, a tie by harp.
    pub fn records(&self) -> Vec<SessionRecord> {
        let mut records: Vec<SessionRecord> = self
            .streams
            .iter()
            .map(|(root, session)| self.record_of(root, session))
            .filter(|record| !record.harp.is_empty())
            .collect();
        records.sort_by(|a, b| {
            let started = |r: &SessionRecord| (r.started_at.seconds, r.started_at.nanos);
            started(b)
                .cmp(&started(a))
                .then_with(|| a.harp.cmp(&b.harp))
        });
        records
    }

    /// The session named `harp`.
    pub fn find(&self, harp: &str) -> Option<SessionRecord> {
        self.records().into_iter().find(|r| r.harp == harp)
    }

    /// The session whose current binding is `native_id`, or whose lineage
    /// holds it: a key an old vendor transcript still names resolves to the
    /// session it was once bound to (Go's `FindBySessionID`).
    pub fn find_by_native_id(&self, native_id: &str) -> Option<SessionRecord> {
        if native_id.is_empty() {
            return None;
        }
        self.records().into_iter().find(|r| {
            r.native_id == native_id || r.rotations.iter().any(|x| x.native_id == native_id)
        })
    }

    /// The transcript of the session with the stable id `id` (owner ruling
    /// 87a: no transcript file; the session's events in the store are the
    /// record): D27's lines, one per capture event, `seq` counting them, as
    /// far as the store held when this index caught up. `None` when the
    /// session has no capture event (or no such session).
    ///
    pub fn transcript(&self, id: &str) -> Option<Vec<daemon_proto::v1::LogEntry>> {
        self.entries_of(id).map(|entries| {
            #[cfg(test)]
            tally::cloned(entries.len());
            entries.to_vec()
        })
    }

    /// Whether the session with the stable id `id` holds a transcript, and
    /// its printed size: the running values the fold keeps, so no entry is
    /// read or cloned.
    pub fn captured(&self, id: &str) -> Option<Captured> {
        let root = self.roots.get(id)?;
        self.transcripts
            .get(root)
            .filter(|folded| !folded.entries.is_empty())
            .map(|folded| Captured {
                bytes: folded.printed,
            })
    }

    /// What the session with the stable id `id` is titled by its first
    /// prompt ([`title_of`]); no transcript is cloned.
    pub fn first_prompt(&self, id: &str) -> Option<String> {
        self.entries_of(id).and_then(title_of)
    }

    /// The transcript of the session with the stable id `id`, as it is held:
    /// none when it holds no line.
    fn entries_of(&self, id: &str) -> Option<&[daemon_proto::v1::LogEntry]> {
        let root = self.roots.get(id)?;
        self.transcripts
            .get(root)
            .map(|folded| folded.entries.as_slice())
            .filter(|entries| !entries.is_empty())
    }

    /// The session with the stable id `id`.
    pub fn find_by_id(&self, id: &str) -> Option<SessionRecord> {
        let root = self.roots.get(id)?;
        let session = self.streams.get(root)?;
        Some(self.record_of(root, session)).filter(|record| !record.harp.is_empty())
    }
}

/// The domains the index folds: the sessions, the projects for their harps
/// (S54), and the runs, whose streams hold the transcripts (ruling "Capture").
pub const SOURCES: [&str; 3] = [SESSION_DOMAIN, PROJECTS_DOMAIN, RUN_DOMAIN];

impl SessionIndex {
    /// The resource name of `record` (S42): its project's harp and its own,
    /// `projects/{project}/sessions/{session}`; while its project has no harp
    /// the project's id stands in for it, so the name is never empty.
    pub fn name_of(&self, record: &SessionRecord) -> String {
        self.name_in(&record.project_id, &record.harp)
    }

    /// The resource name of the session `harp` of the project `project_id`:
    /// the project's harp where it is named, else its id.
    fn name_in(&self, project_id: &str, harp: &str) -> String {
        Some(self.project_harp(project_id).unwrap_or(project_id))
            .and_then(|project| sessions::SessionName::new(project, harp).ok())
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    /// The resource name of the session `session` refers to, where the index
    /// holds it.
    pub fn name_of_ref(&self, session: &SessionRef) -> String {
        self.roots
            .get(&session.session)
            .and_then(|root| self.streams.get(root))
            .map(|held| {
                let state = held.state();
                self.name_in(&state.project_id, &state.harp)
            })
            .unwrap_or_default()
    }

    /// The session `record` as its resource message (S32): what a `Get` of
    /// it returns, as far as the store says (its state is its lock's, which
    /// no read model knows, so it is left unspecified), its title the one
    /// `session title` set (S55) beside the first-prompt summary.
    pub fn resource(&self, record: &SessionRecord) -> daemon_proto::v1::Session {
        let summary = self
            .entries_of(&record.id)
            .and_then(title_of)
            .unwrap_or_default();
        daemon_proto::v1::Session {
            name: self.name_of(record),
            uid: record.id.clone(),
            engine: record.engine.clone(),
            summary,
            start_time: Some(record.started_at.into()),
            end_time: record.ended_at.map(Into::into),
            kept: record.kept,
            owner: record
                .owner
                .as_ref()
                .map(|owner| self.name_of_ref(owner))
                .unwrap_or_default(),
            closed: record.closed,
            children: record
                .children
                .iter()
                .filter_map(|child| child.session.as_ref())
                .map(|child| self.name_of_ref(child))
                .collect(),
            incarnation: record.incarnation,
            title: record.title.clone(),
            native_session: record.native_id.clone(),
            project_root: record.project_dir.clone(),
            output_dir: record.output_dir.clone(),
            rotations: record
                .rotations
                .iter()
                .map(|rotation| daemon_proto::v1::SessionRotation {
                    native_id: rotation.native_id.clone(),
                    transcript_path: rotation.transcript_path.clone(),
                    rotated_at: rotation.rotated_at.map(Into::into),
                })
                .collect(),
            agent: record
                .loadout
                .as_ref()
                .map(|loadout| loadout.agent.clone())
                .unwrap_or_default(),
            profiles: record
                .loadout
                .as_ref()
                .map(|loadout| loadout.profiles.clone())
                .unwrap_or_default(),
            // The tags of a session are the bundles its loadout loaded.
            tags: record
                .loadout
                .as_ref()
                .map(|loadout| loadout.bundles.clone())
                .unwrap_or_default(),
            internal: record.origin == Some(Origin::Internal),
            title_failure: record.title_failure.clone(),
            ..daemon_proto::v1::Session::default()
        }
    }
}

impl Model for SessionIndex {
    const NAME: &'static str = "session-index";

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        SessionIndex::project(self, book)
    }

    /// Moved by a fold that changed a session's row: a transcript line past
    /// what a row shows moves it not.
    fn revision(&self) -> u64 {
        self.revision
    }

    /// A session stream's session, as its resource message.
    fn view(&self, cover: &Cover) -> Option<Any> {
        if cover.domain != SESSION_DOMAIN {
            return None;
        }
        let record = self.find_by_id(&uuid_text(&root(Some(cover))))?;
        Any::from_msg(&self.resource(&record)).ok()
    }
}

/// A [`SessionIndex`] on angzarr-embedded's projector port: what a
/// `CatchUp` hands each session stream's book, and, registered in a kernel,
/// what it hands inline. Every clone is the same fold ([`Held`]).
#[derive(Clone, Default)]
pub struct SessionIndexes(Held<SessionIndex>);

impl SessionIndexes {
    /// An empty index whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> SessionIndexes {
        SessionIndexes(Held::new(Some(fill)))
    }

    /// The index as projected so far.
    pub fn index(&self) -> Lock<'_, SessionIndex> {
        self.0.lock()
    }

    /// Every session's row, as the folds left them: the lock is held only to
    /// copy a handle, so a view of every session holds it for no work that
    /// grows with the sessions.
    pub fn rows(&self) -> SessionRows {
        self.0.lock().rows()
    }

    /// The rows' position: it moves when a fold changes a row, or the index
    /// is told a change ([`Self::notify`]), and not for a fold no row shows
    /// (a transcript line past the first prompt).
    pub fn rows_position(&self) -> u64 {
        self.0.revision_position()
    }

    /// Resolves, with the new rows' position, once it is past `since`: what
    /// a view of every session awaits.
    pub fn rows_changed(&self, since: u64) -> held_projection::Changed<'_, SessionIndex> {
        self.0.revised(since)
    }

    /// The index, locked if its lock is free; none while it is held.
    pub fn try_index(&self) -> Option<Lock<'_, SessionIndex>> {
        self.0.try_lock()
    }

    /// The newest instant the index folded an event of the session `id`
    /// (its stable id, as a record carries it): when the session's stream
    /// last changed as the index has it. None for one it folded nothing of.
    pub fn last_recorded(&self, id: &str) -> Option<Timestamp> {
        let digits: Vec<u8> = id.bytes().filter(|byte| *byte != b'-').collect();
        let root: Vec<u8> = digits
            .chunks(2)
            .map(|pair| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|p| u8::from_str_radix(p, 16).ok())
            })
            .collect::<Option<_>>()?;
        self.0.last_recorded(SESSION_DOMAIN, &root)
    }

    /// The model's position: it moves each time a change is announced, so a
    /// reader that read the model at a position awaits [`Self::changed`]
    /// from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: a future, so a watch is a task and parks no thread.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, SessionIndex> {
        self.0.changed(since)
    }

    /// Wake the watchers with nothing folded: a session's state is its
    /// lock's verdict, and a lock let go is no event.
    pub fn notify(&self) {
        self.0.notify();
    }
}

impl held_projection::Behindness for SessionIndexes {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for SessionIndexes {
    fn name(&self) -> &str {
        self.0.name()
    }

    async fn dispatch(&self, request: &ProjectRequest) -> Result<ProjectResponse, CodedError> {
        self.0.dispatch(request).await
    }
}

/// The record of the session folded from the stream rooted at `root`.
fn record_of(root: &[u8], session: &SessionAggregate) -> SessionRecord {
    #[cfg(test)]
    tally::record();
    let state = session.state();
    SessionRecord {
        id: uuid_text(root),
        harp: state.harp.clone(),
        project_id: state.project_id.clone(),
        project_dir: state.project_dir.clone(),
        output_dir: state.output_dir.clone(),
        engine: state.engine.clone(),
        origin: state.origin,
        native_id: state.native_id.clone(),
        transcript_path: state.transcript_path.clone(),
        engine_version: state.engine_version.clone(),
        rotations: state.rotations.clone(),
        kept: state.kept,
        started_at: state.started_at,
        ended_at: state.ended_at,
        incarnation: state.incarnation,
        last_captured: None,
        owner: state.owner.clone(),
        closed: state.closed,
        children: state.children.clone(),
        title: state.title.clone(),
        title_failure: state.title_failure.clone(),
        name: String::new(),
        loadout: None,
        context: None,
        outbox: state.outbox.clone(),
        context_epoch: 0,
    }
}

/// A stream root as a UUID's hyphenated text; its hex where it is not 16
/// bytes.
fn uuid_text(root: &[u8]) -> String {
    #[cfg(test)]
    tally::id();
    let hex = hex::encode(root);
    if hex.len() != 32 {
        return hex;
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// A session stream's root, as the index tells streams apart by.
fn root(cover: Option<&Cover>) -> Vec<u8> {
    cover
        .and_then(|cover| cover.root.as_ref())
        .map(|r| r.value.to_vec())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
