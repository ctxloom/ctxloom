//! The pending launches' rows, kept in the model's own projection so a start restores them
//! instead of refolding every run and session.
//!
//! Four collections, each holding what the fold keeps under one key:
//!
//! - `runs`: where one run stands (waiting with its enqueue's mode, spec and grant; started;
//!   past), by incarnation and session;
//! - `roots`: one run stream: the key it names, the loadout agent not yet placed, and its lease;
//! - `owed`: an incarnation a session owes and no run took, with the session stream that owes it
//!   (an index column, so a purge of that stream deletes them);
//! - `places`: where a session's lock is, with the launch facts its events say.
//!
//! The spec and the grant are protobuf messages, kept as their wire bytes (hex in the JSON body).
//! A change of what is stored bumps [`SCHEMA`]: the projection is cleared and refolded.

use std::collections::BTreeMap;

use angzarr_embedded::{Any, Payload};
use projection_ports::{
    Cell, Collection, ColumnKind, Doc, IndexColumn, Op, ProjectionError, Shape,
};
use prost::Message;
use runs::{RunEnqueued, RunEvent};
use serde::{Deserialize, Serialize};

use crate::leases::Held;
use crate::{Enqueued, Key, Pending, Place, Stage};

/// The pending launches' schema generation.
pub(crate) const SCHEMA: u32 = 1;

const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};
const ROOTS: Collection = Collection {
    name: "roots",
    index: &[],
};
const OWED: Collection = Collection {
    name: "owed",
    index: &[IndexColumn {
        name: "owner",
        kind: ColumnKind::Text,
    }],
};
const PLACES: Collection = Collection {
    name: "places",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[RUNS, ROOTS, OWED, PLACES],
};

#[derive(Serialize, Deserialize)]
enum StoredStage {
    /// The enqueue's mode, spec and grant, as a `RunEnqueued` event packed and encoded (hex): the
    /// domain's own wire form for them.
    Waiting {
        enqueue: String,
    },
    Started,
    Past,
}

#[derive(Serialize, Deserialize)]
struct StoredRoot {
    key: Option<Key>,
    unplaced: Option<String>,
    lease: Option<StoredLease>,
}

#[derive(Serialize, Deserialize)]
struct StoredLease {
    session: String,
    incarnation: u32,
    lease: Option<(String, u32)>,
    started: bool,
    ended: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredPlace {
    project_dir: String,
    project_id: String,
    harp: String,
    minted: bool,
    loadouts: BTreeMap<u32, String>,
    engine: String,
    workspace: Option<String>,
    native_id: String,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "pending-launches".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn body<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

/// A run's or an owed incarnation's key: the incarnation first, so the session text, which may
/// hold anything, is the rest.
fn key_text(key: &Key) -> String {
    format!("{:010}/{}", key.1, key.0)
}

fn key_of(text: &str) -> Result<Key, ProjectionError> {
    let (incarnation, session) = text.split_once('/').ok_or_else(|| corrupt("a key"))?;
    Ok((session.to_string(), incarnation.parse().map_err(corrupt)?))
}

fn put(collection: &'static str, key: String, index: Vec<Cell>, body: Vec<u8>) -> Op {
    Op::Put(Doc {
        collection,
        key,
        index,
        body,
    })
}

fn gone(collection: &'static str, key: String) -> Op {
    Op::Delete { collection, key }
}

/// The operations that make the projection say what `model` holds of what changed since the last
/// commit.
pub(crate) fn changes(model: &Pending) -> Vec<Op> {
    let dirty = &model.dirty;
    let mut ops = Vec::new();
    for key in &dirty.runs {
        let name = key_text(key);
        ops.push(match model.runs.get(key) {
            None => gone("runs", name),
            Some(stage) => put(
                "runs",
                name,
                Vec::new(),
                body(&match stage {
                    Stage::Waiting(enqueued) => StoredStage::Waiting {
                        enqueue: hex::encode(
                            RunEvent::RunEnqueued(RunEnqueued {
                                mode: enqueued.mode,
                                spec: enqueued.spec.clone(),
                                grant: enqueued.grant.clone(),
                                face: None,
                                session: String::new(),
                                incarnation: 0,
                                harp: String::new(),
                                owner: None,
                                engine: String::new(),
                                location: None,
                            })
                            .to_any()
                            .encode_to_vec(),
                        ),
                    },
                    Stage::Started => StoredStage::Started,
                    Stage::Past => StoredStage::Past,
                }),
            ),
        });
    }
    for root in &dirty.roots {
        let name = hex::encode(root);
        let stored = StoredRoot {
            key: model.keys.get(root).cloned(),
            unplaced: model.unplaced.get(root).cloned(),
            lease: model.leases.held(root).map(|held| StoredLease {
                session: held.session.clone(),
                incarnation: held.incarnation,
                lease: held.lease.clone(),
                started: held.started,
                ended: held.ended,
            }),
        };
        ops.push(
            if stored.key.is_none() && stored.unplaced.is_none() && stored.lease.is_none() {
                gone("roots", name)
            } else {
                put("roots", name, Vec::new(), body(&stored))
            },
        );
    }
    for key in &dirty.owed {
        let name = key_text(key);
        ops.push(match model.owed.get(key) {
            None => gone("owed", name),
            Some(owner) => put(
                "owed",
                name,
                vec![Cell::Text(hex::encode(owner))],
                Vec::new(),
            ),
        });
    }
    for session in &dirty.places {
        ops.push(match model.places.get(session) {
            None => gone("places", session.clone()),
            Some(place) => put(
                "places",
                session.clone(),
                Vec::new(),
                body(&StoredPlace {
                    project_dir: place.project_dir.clone(),
                    project_id: place.project_id.clone(),
                    harp: place.harp.clone(),
                    minted: place.minted,
                    loadouts: place.loadouts.clone(),
                    engine: place.engine.clone(),
                    workspace: place.workspace.clone(),
                    native_id: place.native_id.clone(),
                }),
            ),
        });
    }
    ops
}

/// The enqueue a waiting run's row holds.
fn enqueue_of(text: &str) -> Result<Enqueued, ProjectionError> {
    let any = Any::decode(hex::decode(text).map_err(corrupt)?.as_slice()).map_err(corrupt)?;
    match RunEvent::from_any(&any).map_err(corrupt)? {
        RunEvent::RunEnqueued(enqueued) => Ok(Enqueued {
            mode: enqueued.mode,
            spec: enqueued.spec,
            grant: enqueued.grant,
        }),
        other => Err(corrupt(format!("a waiting run holds {other:?}"))),
    }
}

/// Rebuild `model` from the documents the projection holds.
pub(crate) fn restore(model: &mut Pending, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in docs {
        match doc.collection {
            "runs" => {
                let stage: StoredStage = serde_json::from_slice(&doc.body).map_err(corrupt)?;
                let stage = match stage {
                    StoredStage::Waiting { enqueue } => {
                        Stage::Waiting(Box::new(enqueue_of(&enqueue)?))
                    }
                    StoredStage::Started => Stage::Started,
                    StoredStage::Past => Stage::Past,
                };
                model.runs.insert(key_of(&doc.key)?, stage);
            }
            "roots" => {
                let root = hex::decode(&doc.key).map_err(corrupt)?;
                let stored: StoredRoot = serde_json::from_slice(&doc.body).map_err(corrupt)?;
                if let Some(key) = stored.key {
                    model.keys.insert(root.clone(), key);
                }
                if let Some(agent) = stored.unplaced {
                    model.unplaced.insert(root.clone(), agent);
                }
                if let Some(lease) = stored.lease {
                    model.leases.restore(
                        root,
                        Held {
                            session: lease.session,
                            incarnation: lease.incarnation,
                            lease: lease.lease,
                            started: lease.started,
                            ended: lease.ended,
                        },
                    );
                }
            }
            "owed" => {
                let Some(Cell::Text(owner)) = doc.index.first() else {
                    return Err(corrupt("an owed row without its owner"));
                };
                model
                    .owed
                    .insert(key_of(&doc.key)?, hex::decode(owner).map_err(corrupt)?);
            }
            "places" => {
                let stored: StoredPlace = serde_json::from_slice(&doc.body).map_err(corrupt)?;
                model.places.insert(
                    doc.key,
                    Place {
                        project_dir: stored.project_dir,
                        project_id: stored.project_id,
                        harp: stored.harp,
                        minted: stored.minted,
                        loadouts: stored.loadouts,
                        engine: stored.engine,
                        workspace: stored.workspace,
                        native_id: stored.native_id,
                    },
                );
            }
            _ => {}
        }
    }
    Ok(())
}
