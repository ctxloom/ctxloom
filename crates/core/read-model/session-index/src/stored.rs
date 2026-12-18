//! The index's rows: what a fold changed is a document, written with the fold that made it, so a
//! start restores the index instead of refolding every session, run and project stream.
//!
//! Five collections, each keyed by the root of the stream it concerns (hex). No transcript is
//! among them: the session log holds the one copy of it.
//!
//! - `streams`: a session's folded state, as its state message's bytes;
//! - `context`: the loadout its run last recorded, that recording's run and epoch, and what the
//!   session was told is owed and has been delivered;
//! - `places`: where each incarnation's run was, by session;
//! - `runs`: the session and incarnation of a run stream;
//! - `projects`: a project stream's registration.
//!
//! The session rows ([`crate::SessionRow`]) are not stored: they are derived from what is
//! restored. A change of what is stored bumps [`SCHEMA`]; a change of the session state's type (its package
//! moves with a change of the fold) is in the shape too. Either way the projection is cleared and refolded,
//! never upcast.

use std::collections::BTreeMap;

use projection_ports::{Collection, Doc, Op, ProjectionError, Shape, StateType};
use serde::{Deserialize, Serialize};
use sessions::{SessionAggregate, SessionState};

use crate::{uuid_text, Location, OwedChange, Owing, ProjectRow, SessionIndex};

/// The index's schema generation.
pub(crate) const SCHEMA: u32 = 4;

const STREAMS: Collection = Collection {
    name: "streams",
    index: &[],
};
const CONTEXT: Collection = Collection {
    name: "context",
    index: &[],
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
    collections: &[STREAMS, CONTEXT, PLACES, RUNS, PROJECTS],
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
    name: String,
    root: String,
    git_common_dir: String,
    root_commit: String,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "session-index".to_string(),
        ext_err_txt: why.to_string(),
    }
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
    for root in &dirty.streams {
        ops.push(match index.streams.get(root) {
            Some(session) => put("streams", root, session.state().to_wire_bytes()),
            None => delete("streams", root),
        });
    }
    for root in &dirty.context {
        ops.push(context_op(index, root));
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
            name: row.name.clone(),
            root: row.root.clone(),
            git_common_dir: row.git_common_dir.clone(),
            root_commit: row.root_commit.clone(),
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
                name: stored.name,
                root: stored.root,
                git_common_dir: stored.git_common_dir,
                root_commit: stored.root_commit,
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
