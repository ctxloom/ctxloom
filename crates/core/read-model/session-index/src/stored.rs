//! The index's rows: what a fold changed is a document, written with the fold that made it, so a
//! start restores the index instead of refolding every session, run and project stream.
//!
//! Seven collections, each keyed by the root of the stream it concerns (hex):
//!
//! - `streams`: a session's folded state, as its state message's bytes;
//! - `context`: the loadout its run last recorded, that recording's run and epoch, and what the
//!   session was told is owed and has been delivered;
//! - `transcripts`: how far its transcript was folded (the lines made, the page each run stream
//!   was folded to, its newest instant and its context epoch);
//! - `entries`: one document per transcript line (the `LogEntry` as protobuf), keyed by its
//!   session and arrival number. A line never changes once made, but its `seq` moves when a late
//!   line is placed before it, so `seq` is not stored: a restore orders the lines by their
//!   instants, ties by arrival, as the fold places them, and counts them;
//! - `places`: where each incarnation's run was, by session;
//! - `runs`: the session and incarnation of a run stream;
//! - `projects`: a project stream's registration.
//!
//! The session rows ([`crate::SessionRow`]) are not stored: they are derived from what is
//! restored. A change of what is stored bumps [`SCHEMA`]; a change of the session state's type (its package
//! moves with a change of the fold) is in the shape too. Either way the projection is cleared and refolded,
//! never upcast.

use std::collections::BTreeMap;

use angzarr_embedded::Timestamp;
use daemon_proto::v1::LogEntry;
use projection_ports::{
    Cell, Collection, ColumnKind, Doc, IndexColumn, Op, ProjectionError, Shape, StateType,
};
use prost::Message;
use serde::{Deserialize, Serialize};
use sessions::{SessionAggregate, SessionState};

use crate::{uuid_text, Folded, Location, OwedChange, Owing, ProjectRow, Projection, SessionIndex};

/// The index's schema generation.
pub(crate) const SCHEMA: u32 = 1;

const STREAMS: Collection = Collection {
    name: "streams",
    index: &[],
};
const CONTEXT: Collection = Collection {
    name: "context",
    index: &[],
};
const TRANSCRIPTS: Collection = Collection {
    name: "transcripts",
    index: &[],
};
const ENTRIES: Collection = Collection {
    name: "entries",
    index: &[
        IndexColumn {
            name: "session",
            kind: ColumnKind::Text,
        },
        IndexColumn {
            name: "n",
            kind: ColumnKind::Integer,
        },
    ],
};
const PLACES: Collection = Collection {
    name: "places",
    index: &[],
};
const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};
const PROJECTS: Collection = Collection {
    name: "projects",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[StateType(SessionState::wire_type_name)],
    collections: &[
        STREAMS,
        CONTEXT,
        TRANSCRIPTS,
        ENTRIES,
        PLACES,
        RUNS,
        PROJECTS,
    ],
};

#[derive(Serialize, Deserialize, Clone)]
struct StoredFile {
    tree: String,
    path: String,
    content_id: String,
}

impl From<&sessions::LoadedFile> for StoredFile {
    fn from(file: &sessions::LoadedFile) -> StoredFile {
        StoredFile {
            tree: file.tree.clone(),
            path: file.path.clone(),
            content_id: file.content_id.clone(),
        }
    }
}

impl From<StoredFile> for sessions::LoadedFile {
    fn from(file: StoredFile) -> sessions::LoadedFile {
        sessions::LoadedFile {
            tree: file.tree,
            path: file.path,
            content_id: file.content_id,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredLoadout {
    trees: Vec<String>,
    bundles: Vec<String>,
    files: Vec<StoredFile>,
    agent: String,
    profiles: Vec<String>,
}

impl From<&sessions::Loadout> for StoredLoadout {
    fn from(loadout: &sessions::Loadout) -> StoredLoadout {
        StoredLoadout {
            trees: loadout.trees.clone(),
            bundles: loadout.bundles.clone(),
            files: loadout.files.iter().map(StoredFile::from).collect(),
            agent: loadout.agent.clone(),
            profiles: loadout.profiles.clone(),
        }
    }
}

impl From<StoredLoadout> for sessions::Loadout {
    fn from(loadout: StoredLoadout) -> sessions::Loadout {
        sessions::Loadout {
            trees: loadout.trees,
            bundles: loadout.bundles,
            files: loadout.files.into_iter().map(Into::into).collect(),
            agent: loadout.agent,
            profiles: loadout.profiles,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredOwed {
    tree: String,
    bundles: Vec<String>,
    changed: Vec<StoredFile>,
}

#[derive(Serialize, Deserialize)]
struct StoredOwing {
    told: Vec<StoredOwed>,
    /// Tree, path and the content id last delivered.
    delivered: Vec<(String, String, String)>,
    deliveries: u32,
}

impl From<&Owing> for StoredOwing {
    fn from(owing: &Owing) -> StoredOwing {
        StoredOwing {
            told: owing
                .told
                .iter()
                .map(|told| StoredOwed {
                    tree: told.tree.clone(),
                    bundles: told.bundles.clone(),
                    changed: told.changed.iter().map(StoredFile::from).collect(),
                })
                .collect(),
            delivered: owing
                .delivered
                .iter()
                .map(|((tree, path), id)| (tree.clone(), path.clone(), id.clone()))
                .collect(),
            deliveries: owing.deliveries,
        }
    }
}

impl From<StoredOwing> for Owing {
    fn from(owing: StoredOwing) -> Owing {
        Owing {
            told: owing
                .told
                .into_iter()
                .map(|told| OwedChange {
                    tree: told.tree,
                    bundles: told.bundles,
                    changed: told.changed.into_iter().map(Into::into).collect(),
                })
                .collect(),
            delivered: owing
                .delivered
                .into_iter()
                .map(|(tree, path, id)| ((tree, path), id))
                .collect(),
            deliveries: owing.deliveries,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredContext {
    loadout: Option<StoredLoadout>,
    /// The run (its root, hex) and the epoch of the loadout.
    epoch: Option<(String, u32)>,
    owing: Option<StoredOwing>,
}

#[derive(Serialize, Deserialize)]
struct StoredTranscript {
    arrived: u64,
    /// Lines made, as the fold of the transcript counts them.
    entries: u64,
    /// The page each run stream was folded to, by the run's root (hex).
    high_water: Vec<(String, u64)>,
    last: Option<(i64, i32)>,
    epoch: u32,
}

#[derive(Serialize, Deserialize)]
struct StoredLocation {
    project_dir: String,
    workspace_dir: String,
    output_dir: String,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    /// The session the run belongs to (its root, hex).
    session: Option<String>,
    incarnation: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct StoredProject {
    project_id: String,
    harp: String,
    root: String,
    git_common_dir: String,
    root_commit: String,
    seal_keys: BTreeMap<String, String>,
    current_seal_key: String,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "session-index".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn integer(value: u64) -> Cell {
    Cell::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

fn entry_key(session: &str, n: u64) -> String {
    format!("{session}/{n:020}")
}

fn body<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn put(collection: &'static str, root: &[u8], body: Vec<u8>) -> Op {
    Op::Put(Doc {
        collection,
        key: hex::encode(root),
        index: Vec::new(),
        body,
    })
}

fn delete(collection: &'static str, root: &[u8]) -> Op {
    Op::Delete {
        collection,
        key: hex::encode(root),
    }
}

/// The operations that make the projection say what `index` holds of what changed since the last
/// commit.
pub(crate) fn changes(index: &SessionIndex) -> Vec<Op> {
    let dirty = &index.dirty;
    let mut ops = Vec::new();
    // Forgotten transcripts first: one made again since has its rows put after.
    for root in &dirty.dropped {
        ops.push(Op::DeleteWhere {
            collection: "entries",
            column: "session",
            equals: Cell::Text(hex::encode(root)),
        });
        ops.push(delete("transcripts", root));
    }
    for root in &dirty.streams {
        ops.push(match index.streams.get(root) {
            Some(session) => put("streams", root, session.state().to_wire_bytes()),
            None => delete("streams", root),
        });
    }
    for root in &dirty.context {
        ops.push(context_op(index, root));
    }
    for root in &dirty.transcripts {
        ops.push(match index.transcripts.get(root) {
            Some(folded) => put("transcripts", root, body(&transcript_of(folded))),
            None => delete("transcripts", root),
        });
    }
    for (root, n) in &dirty.entries {
        let line = index.transcripts.get(root).and_then(|folded| {
            let at = folded.arrivals.iter().position(|arrival| arrival == n)?;
            folded.entries.get(at)
        });
        if let Some(line) = line {
            let session = hex::encode(root);
            ops.push(Op::Put(Doc {
                collection: "entries",
                key: entry_key(&session, *n),
                index: vec![Cell::Text(session), integer(*n)],
                body: line.encode_to_vec(),
            }));
        }
    }
    for root in &dirty.places {
        ops.push(match index.places.get(root) {
            Some(places) => put("places", root, body(&places_of(places))),
            None => delete("places", root),
        });
    }
    for root in &dirty.runs {
        ops.push(run_op(index, root));
    }
    for root in &dirty.projects {
        ops.push(match index.projects.get(root) {
            Some(row) => put("projects", root, body(&StoredProject::from(row))),
            None => delete("projects", root),
        });
    }
    ops
}

fn context_op(index: &SessionIndex, root: &[u8]) -> Op {
    let loadout = index.loadouts.get(root).map(StoredLoadout::from);
    let epoch = index
        .loadout_epochs
        .get(root)
        .map(|(run, epoch)| (hex::encode(run), *epoch));
    let owing = index.owing.get(root).map(StoredOwing::from);
    if loadout.is_none() && epoch.is_none() && owing.is_none() {
        return delete("context", root);
    }
    put(
        "context",
        root,
        body(&StoredContext {
            loadout,
            epoch,
            owing,
        }),
    )
}

fn transcript_of(folded: &Folded) -> StoredTranscript {
    StoredTranscript {
        arrived: folded.arrived,
        entries: folded.projection.entries(),
        high_water: folded
            .projection
            .high_water()
            .map(|(run, at)| (hex::encode(run), at))
            .collect(),
        last: folded.last.map(|last| (last.seconds, last.nanos)),
        epoch: folded.epoch,
    }
}

fn places_of(places: &BTreeMap<u32, Location>) -> Vec<(u32, StoredLocation)> {
    places
        .iter()
        .map(|(incarnation, place)| {
            (
                *incarnation,
                StoredLocation {
                    project_dir: place.project_dir.clone(),
                    workspace_dir: place.workspace_dir.clone(),
                    output_dir: place.output_dir.clone(),
                },
            )
        })
        .collect()
}

fn run_op(index: &SessionIndex, root: &[u8]) -> Op {
    let session = index.run_sessions.get(root).map(hex::encode);
    let incarnation = index.run_incarnations.get(root).copied();
    if session.is_none() && incarnation.is_none() {
        return delete("runs", root);
    }
    put(
        "runs",
        root,
        body(&StoredRun {
            session,
            incarnation,
        }),
    )
}

impl From<&ProjectRow> for StoredProject {
    fn from(row: &ProjectRow) -> StoredProject {
        StoredProject {
            project_id: row.project_id.clone(),
            harp: row.harp.clone(),
            root: row.root.clone(),
            git_common_dir: row.git_common_dir.clone(),
            root_commit: row.root_commit.clone(),
            seal_keys: row.seal_keys.clone(),
            current_seal_key: row.current_seal_key.clone(),
        }
    }
}

fn root_of(doc: &Doc) -> Result<Vec<u8>, ProjectionError> {
    hex::decode(&doc.key).map_err(corrupt)
}

fn json<'a, T: Deserialize<'a>>(doc: &'a Doc) -> Result<T, ProjectionError> {
    serde_json::from_slice(&doc.body).map_err(corrupt)
}

/// Rebuild `index` from the documents the projection holds.
pub(crate) fn restore(index: &mut SessionIndex, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    let of = |collection: &'static str| docs.iter().filter(move |doc| doc.collection == collection);
    for doc in of("projects") {
        let stored: StoredProject = json(doc)?;
        index.projects.insert(
            root_of(doc)?,
            ProjectRow {
                project_id: stored.project_id,
                harp: stored.harp,
                root: stored.root,
                git_common_dir: stored.git_common_dir,
                root_commit: stored.root_commit,
                seal_keys: stored.seal_keys,
                current_seal_key: stored.current_seal_key,
            },
        );
    }
    for doc in of("streams") {
        let root = root_of(doc)?;
        let state = SessionState::from_wire_bytes(&doc.body).map_err(corrupt)?;
        index.roots.insert(uuid_text(&root), root.clone());
        index.streams.insert(
            root,
            sessions::adapters::Session(SessionAggregate::from_state(state)),
        );
    }
    for doc in of("context") {
        let root = root_of(doc)?;
        let stored: StoredContext = json(doc)?;
        if let Some(loadout) = stored.loadout {
            index.loadouts.insert(root.clone(), loadout.into());
        }
        if let Some((run, epoch)) = stored.epoch {
            let run = hex::decode(run).map_err(corrupt)?;
            index.loadout_epochs.insert(root.clone(), (run, epoch));
        }
        if let Some(owing) = stored.owing {
            index.owing.insert(root, owing.into());
        }
    }
    restore_transcripts(index, &docs)?;
    for doc in of("places") {
        let places: Vec<(u32, StoredLocation)> = json(doc)?;
        index.places.insert(
            root_of(doc)?,
            places
                .into_iter()
                .map(|(incarnation, place)| {
                    (
                        incarnation,
                        Location {
                            project_dir: place.project_dir,
                            workspace_dir: place.workspace_dir,
                            output_dir: place.output_dir,
                        },
                    )
                })
                .collect(),
        );
    }
    for doc in of("runs") {
        let root = root_of(doc)?;
        let stored: StoredRun = json(doc)?;
        if let Some(session) = stored.session {
            let session = hex::decode(session).map_err(corrupt)?;
            index.run_sessions.insert(root.clone(), session);
        }
        if let Some(incarnation) = stored.incarnation {
            index.run_incarnations.insert(root, incarnation);
        }
    }
    index.refresh_all();
    Ok(())
}

/// The transcripts: each one's fold, then its lines in the order the fold places them.
fn restore_transcripts(index: &mut SessionIndex, docs: &[Doc]) -> Result<(), ProjectionError> {
    for doc in docs.iter().filter(|doc| doc.collection == "transcripts") {
        let stored: StoredTranscript = json(doc)?;
        let high_water = stored
            .high_water
            .into_iter()
            .map(|(run, at)| hex::decode(run).map(|run| (run, at)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(corrupt)?;
        index.transcripts.insert(
            root_of(doc)?,
            Folded {
                projection: Projection::restored(stored.entries, high_water),
                entries: Vec::new(),
                arrivals: Vec::new(),
                arrived: stored.arrived,
                printed: 0,
                last: stored
                    .last
                    .map(|(seconds, nanos)| Timestamp { seconds, nanos }),
                epoch: stored.epoch,
            },
        );
    }
    let mut lines: BTreeMap<Vec<u8>, Vec<(u64, LogEntry)>> = BTreeMap::new();
    for doc in docs.iter().filter(|doc| doc.collection == "entries") {
        let (Some(Cell::Text(session)), Some(Cell::Integer(n))) =
            (doc.index.first(), doc.index.get(1))
        else {
            return Err(corrupt("a transcript line without its columns"));
        };
        let root = hex::decode(session).map_err(corrupt)?;
        let line = LogEntry::decode(doc.body.as_slice()).map_err(corrupt)?;
        lines
            .entry(root)
            .or_default()
            .push((u64::try_from(*n).map_err(corrupt)?, line));
    }
    for (root, mut held) in lines {
        let folded = index
            .transcripts
            .get_mut(&root)
            .ok_or_else(|| corrupt("a line of a transcript the rows do not hold"))?;
        let at = |line: &LogEntry| line.time.as_ref().map(|time| (time.seconds, time.nanos));
        // The fold places a line after every one no later than it: by instant, ties by arrival.
        held.sort_by_key(|(n, line)| (at(line), *n));
        for (seq, (n, mut line)) in held.into_iter().enumerate() {
            line.seq = seq as u64;
            folded.printed += crate::view::printed_len(&line);
            folded.arrivals.push(n);
            folded.entries.push(line);
        }
    }
    Ok(())
}
