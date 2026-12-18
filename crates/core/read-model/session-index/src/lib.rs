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
//! - Started over a projection of its own ([`SessionIndexes::stored`]) it keeps what it folded as
//!   rows written with the fold that made them, restores them at a start and resumes its catch-up
//!   from the stored marks, so nothing refolds from sequence 0. The rows ([`SessionRow`]s) are
//!   derived again from what is restored.
//! - [`title_of`] is a session's title, [`Retention`] the rule that keeps its
//!   transcript, and [`stamp`] the instants as the rows show them.

pub mod conversation;
pub mod log;
mod retention;
pub mod stamp;
mod stored;
#[cfg(test)]
mod tally;
mod title;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{
    Aggregate, Any, CatchUp, PageContext, Payload, PayloadError, ProjectorHandler, Timestamp,
};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection as Store, ProjectionError, Shape};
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
    pub loadout: Option<sessions::Loadout>,
    /// What its context covers and what it is owed (step 10c U13
    /// rework): none until a loadout is recorded.
    pub context: Option<Handed>,
    /// Where its outbox stands, as its last outbox fact said (queued,
    /// draining or clear): none until one is recorded.
    pub outbox: Option<sessions::OutboxState>,
    /// How many times its engine's conversation was reset: the context
    /// epoch a hook's delivery of messages is keyed by.
    pub context_epoch: u32,
    /// Where it last was (ruling D-locations-session): the location its latest
    /// run's enqueue recorded, else what its mint says while a session holds
    /// it; none for a session of neither.
    pub last_location: Option<Location>,
}

/// Where a session last was (ruling D-locations-session), as its latest run's
/// records and its mint's say: ids resolved to places by the machine the
/// enqueue ran on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Location {
    /// The project's directory, as the enqueue resolved it.
    pub project_dir: String,
    /// The directory the run works in (its checkout, for a worktree child),
    /// as its runner started there; empty until it did.
    pub workspace_dir: String,
    /// The folder its readable outputs go to.
    pub output_dir: String,
}

impl Location {
    /// Where the run works: its workspace where its runner said one, else
    /// the project.
    pub fn works_in(&self) -> &str {
        match self.workspace_dir.is_empty() {
            true => &self.project_dir,
            false => &self.workspace_dir,
        }
    }
}

/// What the mint of a session says of where it is, while the session holds
/// it: the readers' location before any run has said.
fn location_of_mint(state: &sessions::SessionState) -> Option<Location> {
    (!state.project_dir.is_empty() || !state.output_dir.is_empty()).then(|| Location {
        project_dir: state.project_dir.clone(),
        output_dir: state.output_dir.clone(),
        ..Location::default()
    })
}

/// What a session is owed since its context was assembled (owner
/// 2026-11-18: "the projection updates the worker agents"): the changes
/// the session recorded as owed (`ContentOwed`), less what a delivery or a
/// re-recorded loadout has since given it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handed {
    /// The changes owed, in the order recorded.
    pub owed: Vec<OwedChange>,
    /// How many deliveries the session has had: what the next one's key
    /// advances on, so the same files delivered again after another
    /// delivery (a file changed and changed back) are a delivery of their own.
    pub deliveries: u32,
}

/// One library change a session is owed (`ContentOwed`): the files of a
/// tree, each with the content id it holds now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwedChange {
    pub tree: String,
    /// The loadout's bundles (and `config`) it touched, sorted.
    pub bundles: Vec<String>,
    /// The owed files with their ids, sorted by path.
    pub changed: Vec<sessions::LoadedFile>,
}

impl Handed {
    /// Every file owed with the id it now holds, sorted, each once: what a
    /// delivery covers.
    pub fn owed_files(&self) -> Vec<sessions::LoadedFile> {
        let named: std::collections::BTreeSet<(String, String, String)> = self
            .owed
            .iter()
            .flat_map(|owed| {
                owed.changed.iter().map(|file| {
                    (
                        file.tree.clone(),
                        file.path.clone(),
                        file.content_id.clone(),
                    )
                })
            })
            .collect();
        named
            .into_iter()
            .map(|(tree, path, content_id)| sessions::LoadedFile {
                tree,
                path,
                content_id,
            })
            .collect()
    }

    /// Every path owed, with its tree, sorted, each once.
    pub fn owed_paths(&self) -> Vec<(String, String)> {
        let named: std::collections::BTreeSet<(String, String)> = self
            .owed
            .iter()
            .flat_map(|owed| {
                owed.changed
                    .iter()
                    .map(|file| (owed.tree.clone(), file.path.clone()))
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
}

/// What a session was told is owed it, and what it has been delivered since:
/// the raw record, from which [`Handed`] is derived against the loadout.
#[derive(Clone, Debug, Default)]
struct Owing {
    told: Vec<OwedChange>,
    /// The id each file was last delivered at, by tree and path: a file that
    /// changes back to an id it held before is a change, since only the LAST
    /// delivery says what the context holds.
    delivered: BTreeMap<(String, String), String>,
    /// How many deliveries the session has had.
    deliveries: u32,
}

impl Owing {
    /// The index of the last told change that names `file` at its id.
    fn told_at(&self, file: &sessions::LoadedFile) -> Option<usize> {
        self.told
            .iter()
            .rposition(|told| holds(&told.changed, file))
    }

    /// A delivery of `files`: each file's told changes up to the one that
    /// named it at the id given are given (an earlier told id is superseded,
    /// a later one, told while the delivery was made, stays owed), and a change
    /// with no file left is gone. The last id a file was delivered at is kept.
    fn deliver(&mut self, files: &[sessions::LoadedFile]) {
        self.deliveries += 1;
        let mut named: Vec<(Option<usize>, &sessions::LoadedFile)> = files
            .iter()
            .map(|file| (self.told_at(file), file))
            .collect();
        // The latest told last, so it is the id kept for a path named twice.
        named.sort_by_key(|(at, _)| *at);
        let named: Vec<(Option<usize>, sessions::LoadedFile)> = named
            .into_iter()
            .map(|(at, file)| (at, file.clone()))
            .collect();
        for (at, file) in named {
            self.delivered.insert(
                (file.tree.clone(), file.path.clone()),
                file.content_id.clone(),
            );
            let Some(at) = at else { continue };
            for told in self.told.iter_mut().take(at + 1) {
                told.changed
                    .retain(|held| !(held.tree == file.tree && held.path == file.path));
            }
        }
        self.told.retain(|told| !told.changed.is_empty());
    }

    /// Whether `file` was last delivered at its id.
    fn given(&self, file: &sessions::LoadedFile) -> bool {
        self.delivered
            .get(&(file.tree.clone(), file.path.clone()))
            .is_some_and(|id| id == &file.content_id)
    }

    /// What is owed against `loadout`: the told changes, less each file the
    /// loadout holds at the id it was told at (a re-recorded loadout is a
    /// fresh assembly of them).
    fn owed(&self, loadout: &sessions::Loadout) -> Handed {
        let owed = self
            .told
            .iter()
            .filter_map(|told| {
                let changed: Vec<sessions::LoadedFile> = told
                    .changed
                    .iter()
                    .filter(|file| !holds(&loadout.files, file))
                    .cloned()
                    .collect();
                (!changed.is_empty()).then(|| OwedChange {
                    changed,
                    ..told.clone()
                })
            })
            .collect();
        Handed {
            owed,
            deliveries: self.deliveries,
        }
    }
}

/// Whether `held` has `file` at its id.
fn holds(held: &[sessions::LoadedFile], file: &sessions::LoadedFile) -> bool {
    held.iter().any(|given| {
        given.tree == file.tree && given.path == file.path && given.content_id == file.content_id
    })
}

/// The run's loadout as the sessions domain's copy of the shared type, which
/// a session's record names.
fn session_loadout(loadout: &runs::Loadout) -> sessions::Loadout {
    sessions::Loadout {
        trees: loadout.trees.clone(),
        bundles: loadout.bundles.clone(),
        files: loadout
            .files
            .iter()
            .map(|file| sessions::LoadedFile {
                tree: file.tree.clone(),
                path: file.path.clone(),
                content_id: file.content_id.clone(),
            })
            .collect(),
        agent: loadout.agent.clone(),
        profiles: loadout.profiles.clone(),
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
    streams: BTreeMap<Vec<u8>, sessions::adapters::Session<SessionAggregate>>,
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
    /// Where each session's runs are (ruling D-locations-session), by root and
    /// incarnation: what each run's records say, so a stream folded late does
    /// not replace a later run's, and the latest incarnation's is the
    /// session's `last_location`.
    places: BTreeMap<Vec<u8>, BTreeMap<u32, Location>>,
    /// The incarnation each run stream is, by the run's root (its enqueue
    /// names it).
    run_incarnations: BTreeMap<Vec<u8>, u32>,
    /// Each session's last recorded loadout (step 10c U13), by root, and
    /// what its context covers and is owed.
    loadouts: BTreeMap<Vec<u8>, sessions::Loadout>,
    /// The run and the epoch of each session's loadout: a recording of the
    /// same run at an earlier epoch (one that arrived late) is not the
    /// session's. A run's epochs start again at 0, so another run's is.
    loadout_epochs: BTreeMap<Vec<u8>, (Vec<u8>, u32)>,
    /// What each session was told is owed it and what has been delivered it,
    /// by root: kept apart from the loadout, which is another stream's, so
    /// what is owed is the same whichever stream a catch-up folds first.
    owing: BTreeMap<Vec<u8>, Owing>,
    /// Every session's row, rebuilt for the sessions a fold touched.
    rows: SessionRows,
    /// Moved each time a fold changes a row ([`Model::revision`]).
    revision: u64,
    /// What changed since the last commit to the projection.
    dirty: Dirty,
}

/// What the projection has not yet been told, by the root of the stream each concerns.
#[derive(Default)]
struct Dirty {
    /// Session streams folded (or forgotten).
    streams: BTreeSet<Vec<u8>>,
    /// Sessions whose loadout, its epoch or what they are owed changed.
    context: BTreeSet<Vec<u8>>,
    /// Sessions whose transcript's fold changed.
    transcripts: BTreeSet<Vec<u8>>,
    /// Transcript lines made, by session and arrival number.
    entries: BTreeSet<(Vec<u8>, u64)>,
    /// Sessions whose transcript was forgotten: every line of it goes.
    dropped: BTreeSet<Vec<u8>>,
    /// Sessions whose places changed.
    places: BTreeSet<Vec<u8>>,
    /// Run streams whose session or incarnation changed.
    runs: BTreeSet<Vec<u8>>,
    /// Project streams folded (or forgotten).
    projects: BTreeSet<Vec<u8>>,
}

/// A session's transcript as folded so far.
struct Folded {
    projection: Projection,
    entries: Vec<daemon_proto::v1::LogEntry>,
    /// The arrival number of each of `entries`, in step with it: how many lines the transcript
    /// had made before it. What a line's row is keyed by, since its `seq` moves.
    arrivals: Vec<u64>,
    /// How many lines the transcript has made.
    arrived: u64,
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

impl Folded {
    /// `entry` among the entries, after every one no later than it: runs'
    /// streams are folded one after another, so a catch-up meets a later
    /// run's lines before an earlier run's late ones, and the transcript is in
    /// the order its lines happened whichever it met first. An entry placed
    /// before the end moves the `seq` of those after it.
    fn insert_by_time(&mut self, mut entry: daemon_proto::v1::LogEntry) {
        let at = |entry: &daemon_proto::v1::LogEntry| {
            entry.time.as_ref().map(|time| (time.seconds, time.nanos))
        };
        let place = self.entries.partition_point(|held| at(held) <= at(&entry));
        entry.seq = place as u64;
        self.entries.insert(place, entry);
        self.arrivals.insert(place, self.arrived);
        self.arrived += 1;
        for (seq, later) in self.entries.iter_mut().enumerate().skip(place + 1) {
            later.seq = seq as u64;
        }
    }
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
        match index.positions() {
            Some(positions) => CatchUp::tracked(&SOURCES, index, positions),
            None => CatchUp::new(&SOURCES, index),
        }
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
                self.dirty.projects.insert(root.clone());
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            self.dirty.projects.insert(root.clone());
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
            .is_some_and(|c| c.aggregate == RUN_DOMAIN)
        {
            return self.project_run(book);
        }
        if book
            .cover
            .as_ref()
            .is_some_and(|c| c.aggregate == PROJECTS_DOMAIN)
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
        if book.pages.is_empty() {
            return Ok(());
        }
        if !self.streams.contains_key(&root) {
            self.roots.insert(uuid_text(&root), root.clone());
        }
        let mut session = self.streams.remove(&root).unwrap_or_default();
        self.dirty.streams.insert(root.clone());
        let mut closed = false;
        for page in &book.pages {
            if tombstone::is(page) {
                self.forget_transcript(&root);
                let runs = &mut self.dirty.runs;
                self.run_sessions.retain(|run, session| {
                    let keep = *session != root;
                    if !keep {
                        runs.insert(run.clone());
                    }
                    keep
                });
                self.loadouts.remove(&root);
                self.loadout_epochs.remove(&root);
                self.owing.remove(&root);
                self.dirty.context.insert(root.clone());
                session = sessions::adapters::Session::default();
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
                sequence: page.sequence.unwrap_or_default(),
                meta: page.meta.as_ref(),
            };
            let event = SessionEvent::from_any(event)?;
            <sessions::adapters::Session<SessionAggregate> as Aggregate>::apply(
                &mut session,
                &event,
                &at,
            );
            self.handed(&root, &event);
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

    /// What `event` on the stream rooted at `root` says of what the session
    /// is owed: a change told by content id, and a delivery of the files it
    /// covers. The loadout is the run's ([`SessionIndex::project_run`]).
    fn handed(&mut self, root: &[u8], event: &SessionEvent) {
        match event {
            SessionEvent::ContentOwed(owed) => {
                self.dirty.context.insert(root.to_vec());
                let mut changed = owed.changed.clone();
                changed.sort_by(|a, b| a.path.cmp(&b.path));
                let owing = self.owing.entry(root.to_vec()).or_default();
                // Files this session was last delivered at these ids are given.
                changed.retain(|file| !owing.given(file));
                if changed.is_empty() {
                    return;
                }
                let known = owing
                    .told
                    .iter_mut()
                    .find(|o| o.tree == owed.tree && o.changed == changed);
                match known {
                    Some(known) => {
                        let mut bundles: std::collections::BTreeSet<String> =
                            known.bundles.drain(..).collect();
                        bundles.extend(owed.bundles.iter().cloned());
                        known.bundles = bundles.into_iter().collect();
                    }
                    None => owing.told.push(OwedChange {
                        tree: owed.tree.clone(),
                        bundles: owed.bundles.clone(),
                        changed,
                    }),
                }
            }
            SessionEvent::ContextRedelivered(redelivered) => {
                self.dirty.context.insert(root.to_vec());
                self.owing
                    .entry(root.to_vec())
                    .or_default()
                    .deliver(&redelivered.files);
            }
            _ => {}
        }
    }

    /// The transcript of the session `root` forgotten, every line of it with it.
    fn forget_transcript(&mut self, root: &[u8]) {
        self.transcripts.remove(root);
        self.dirty.transcripts.remove(root);
        self.dirty.entries.retain(|(of, _)| of != root);
        self.dirty.dropped.insert(root.to_vec());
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
        self.dirty.transcripts.insert(session.to_vec());
        let folded = self
            .transcripts
            .entry(session.to_vec())
            .or_insert_with(|| Folded {
                projection: Projection::new(),
                entries: Vec::new(),
                arrivals: Vec::new(),
                arrived: 0,
                printed: 0,
                last: None,
                epoch: 0,
            });
        if let Some(entry) = folded.projection.fold(run, sequence, recorded, event) {
            if folded
                .last
                .is_none_or(|last| (last.seconds, last.nanos) <= (recorded.seconds, recorded.nanos))
            {
                folded.last = Some(recorded);
            }
            folded.printed += view::printed_len(&entry);
            folded.insert_by_time(entry);
            self.dirty
                .entries
                .insert((session.to_vec(), folded.arrived - 1));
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

    /// What the run stream `run`'s event says of where its session is: the
    /// location its enqueue resolved, the directory its runner started in.
    /// The session whose record it changed, if it did.
    fn locate(&mut self, run: &[u8], event: &RunEvent) -> Option<Vec<u8>> {
        let (session, incarnation) = match event {
            RunEvent::RunEnqueued(enqueued) => {
                let session = uuid::Uuid::parse_str(&enqueued.session).ok()?;
                self.run_incarnations
                    .insert(run.to_vec(), enqueued.incarnation);
                self.dirty.runs.insert(run.to_vec());
                (session.as_bytes().to_vec(), enqueued.incarnation)
            }
            _ => (
                self.run_sessions.get(run)?.clone(),
                *self.run_incarnations.get(run)?,
            ),
        };
        self.dirty.places.insert(session.clone());
        let place = self
            .places
            .entry(session.clone())
            .or_default()
            .entry(incarnation)
            .or_default();
        match event {
            RunEvent::RunEnqueued(enqueued) => {
                let location = enqueued.location.as_ref()?;
                place.project_dir.clone_from(&location.project_dir);
                place.output_dir.clone_from(&location.output_dir);
            }
            RunEvent::RunnerStartedRecorded(started) => {
                place.workspace_dir.clone_from(&started.workspace);
            }
            _ => return None,
        }
        Some(session)
    }

    /// Fold `book`, one run stream's events. The loadout a run records is the
    /// session's (`loadouts`), which a re-record replaces; what the session
    /// is owed is read against it ([`Owing::owed`]), so which stream a
    /// catch-up folds first is of no matter. The engine's observations are
    /// the session's transcript: the session a run belongs to is the one its
    /// first event, `RunEnqueued`, names. A tombstone is the run's purge,
    /// which a session's own destroy accompanies.
    pub fn project_run(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let run = root(book.cover.as_ref());
        let mut touched = Vec::new();
        for page in &book.pages {
            if tombstone::is(page) {
                self.run_sessions.remove(&run);
                self.run_incarnations.remove(&run);
                self.dirty.runs.insert(run.clone());
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let event = RunEvent::from_any(event)?;
            match &event {
                RunEvent::RunEnqueued(enqueued) => {
                    if let Ok(session) = uuid::Uuid::parse_str(&enqueued.session) {
                        let root = session.as_bytes().to_vec();
                        self.run_sessions.insert(run.clone(), root);
                        self.dirty.runs.insert(run.clone());
                    }
                    touched.extend(self.locate(&run, &event));
                }
                RunEvent::RunnerStartedRecorded(_) => {
                    touched.extend(self.locate(&run, &event));
                }
                RunEvent::LoadoutRecorded(recorded) => {
                    let Ok(session) = sessions::parse_id(&recorded.session) else {
                        continue;
                    };
                    let root = session.as_bytes().to_vec();
                    let stale = self
                        .loadout_epochs
                        .get(&root)
                        .is_some_and(|(held, epoch)| held == &run && recorded.epoch < *epoch);
                    if stale {
                        continue;
                    }
                    self.loadout_epochs
                        .insert(root.clone(), (run.clone(), recorded.epoch));
                    self.loadouts
                        .insert(root.clone(), session_loadout(&recorded.loadout));
                    self.dirty.context.insert(root.clone());
                    touched.push(root);
                }
                _ => {
                    let Some(session) = self.run_sessions.get(&run).cloned() else {
                        continue;
                    };
                    let recorded = page
                        .meta
                        .as_ref()
                        .and_then(|meta| meta.recorded_at)
                        .unwrap_or_default();
                    self.transcribe(
                        (&session, &run),
                        page.sequence.map_or(0, |at| at.sequence),
                        recorded,
                        &event,
                    );
                    touched.push(session);
                }
            }
        }
        touched.sort();
        touched.dedup();
        for session in touched {
            self.refresh_session(&uuid_text(&session));
        }
        Ok(())
    }

    /// Where the session `root` last was: its latest run's records, a place
    /// they leave empty read from what its mint says (`minted`).
    fn location_of(&self, root: &[u8], minted: Option<&Location>) -> Option<Location> {
        let latest = self
            .places
            .get(root)
            .and_then(|runs| runs.last_key_value())
            .map(|(_, location)| location);
        let Some(latest) = latest else {
            return minted.cloned();
        };
        let held = |own: &String, said: Option<&String>| match own.is_empty() {
            true => said.cloned().unwrap_or_default(),
            false => own.clone(),
        };
        Some(Location {
            project_dir: held(&latest.project_dir, minted.map(|m| &m.project_dir)),
            output_dir: held(&latest.output_dir, minted.map(|m| &m.output_dir)),
            ..latest.clone()
        })
    }

    /// The record of the session folded from the stream rooted at `root`.
    fn record_of(&self, root: &[u8], session: &SessionAggregate) -> SessionRecord {
        let record = record_of(root, session);
        SessionRecord {
            last_captured: self.transcripts.get(root).and_then(|t| t.last),
            context_epoch: self.transcripts.get(root).map_or(0, |t| t.epoch),
            last_location: self.location_of(root, record.last_location.as_ref()),
            name: self.name_of(&record),
            loadout: self.loadouts.get(root).cloned(),
            context: self.loadouts.get(root).map(|loadout| {
                self.owing
                    .get(root)
                    .map_or_else(Handed::default, |owing| owing.owed(loadout))
            }),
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
        // A stream holding no mint is no session: it has no name (a close
        // intent held for a child not yet minted).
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

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<SessionIndex as Model>::NAME)
}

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
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn row_changes(&self) -> Vec<Op> {
        stored::changes(self)
    }

    fn rows_saved(&mut self) {
        self.dirty = Dirty::default();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        stored::restore(self, docs)
    }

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
        if cover.aggregate != SESSION_DOMAIN {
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
    /// The index kept in `store`: restored from its rows, the catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    ///
    /// # Errors
    ///
    /// [`ProjectionError`] where the projection cannot be read or holds rows this build cannot.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Store>,
    ) -> Result<SessionIndexes, ProjectionError> {
        Held::stored(fill, store).map(SessionIndexes)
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

    /// The read model keeps its own position when it keeps a projection of its own.
    fn keeper(&self) -> Option<&dyn angzarr_embedded::angzarr_router::router::PositionKeeper> {
        self.0.keeper()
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
        last_location: location_of_mint(state),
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
