//! The run feed's rows: what a run still owes its client, kept in the feed's own
//! projection so a start restores it instead of refolding every run.
//!
//! Two collections. `runs` holds one document per run: how it is faced and the
//! bookkeeping a refusal needs (the turns open, the shape of every turn and steer
//! ever owed, the held and the counts). `owed` holds one row per item still owed
//! (and the run's end): the rows a turn prep reads past a sequence. The two are
//! written in one commit per fold and rebuilt into a [`Run`] by a start.
//!
//! The bodies are JSON of the types below: derived data under a schema number, so
//! a change of them bumps [`SCHEMA`] and the projection is cleared and refolded,
//! never upcast.

use std::collections::{BTreeMap, BTreeSet};

use projection_ports::{
    Cell, Collection, ColumnKind, Doc, IndexColumn, Op, ProjectionError, Shape,
};
use runs::{EndCause, Face, Requester, TurnDelivery};
use serde::{Deserialize, Serialize};

use crate::{Owed, OwedClear, OwedEnd, OwedInterrupt, OwedJoin, OwedStop, OwedTurn, Owing, Run};

/// The run feed's schema generation.
pub(crate) const SCHEMA: u32 = 1;

pub(crate) const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};

pub(crate) const OWED: Collection = Collection {
    name: "owed",
    index: &[
        IndexColumn {
            name: "run",
            kind: ColumnKind::Text,
        },
        IndexColumn {
            name: "sequence",
            kind: ColumnKind::Integer,
        },
        IndexColumn {
            name: "ended",
            kind: ColumnKind::Integer,
        },
    ],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[RUNS, OWED],
};

#[derive(Serialize, Deserialize)]
enum StoredOwing {
    Turn {
        prompt_ref: String,
        resume: bool,
        message_ids: Vec<String>,
        delivery: i32,
        session: String,
    },
    Join {
        turn: u64,
        message_ids: Vec<String>,
        session: String,
    },
    Interrupt {
        turn: u64,
    },
    Clear {
        clear_id: String,
        session: String,
    },
    Stop {
        reason: String,
        requester: Option<(String, String)>,
        cause: String,
    },
    End {
        cause: i32,
    },
}

#[derive(Serialize, Deserialize)]
struct StoredOwed {
    sequence: u64,
    held: bool,
    attempts: u32,
    item: StoredOwing,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    face: Option<i32>,
    open: Vec<u64>,
    sessions: Vec<(u64, String)>,
    shapes: Vec<(u64, StoredOwing)>,
    held: Vec<u64>,
    attempts: Vec<(u64, u32)>,
}

fn stored(item: &Owing) -> StoredOwing {
    match item {
        Owing::Turn(turn) => StoredOwing::Turn {
            prompt_ref: turn.prompt_ref.clone(),
            resume: turn.resume,
            message_ids: turn.message_ids.clone(),
            delivery: i32::from(turn.delivery),
            session: turn.session.clone(),
        },
        Owing::Join(join) => StoredOwing::Join {
            turn: join.turn,
            message_ids: join.message_ids.clone(),
            session: join.session.clone(),
        },
        Owing::Interrupt(cut) => StoredOwing::Interrupt { turn: cut.turn },
        Owing::Clear(clear) => StoredOwing::Clear {
            clear_id: clear.clear_id.clone(),
            session: clear.session.clone(),
        },
        Owing::Stop(stop) => StoredOwing::Stop {
            reason: stop.reason.clone(),
            requester: stop
                .requester
                .as_ref()
                .map(|who| (who.project_id.clone(), who.session.clone())),
            cause: stop.cause.clone(),
        },
        Owing::End(end) => StoredOwing::End {
            cause: i32::from(end.cause),
        },
    }
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "run-feed".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn owing(stored: StoredOwing) -> Result<Owing, ProjectionError> {
    Ok(match stored {
        StoredOwing::Turn {
            prompt_ref,
            resume,
            message_ids,
            delivery,
            session,
        } => Owing::Turn(OwedTurn {
            prompt_ref,
            resume,
            message_ids,
            delivery: TurnDelivery::try_from(delivery)
                .map_err(|e| corrupt(format!("delivery: {e}")))?,
            session,
        }),
        StoredOwing::Join {
            turn,
            message_ids,
            session,
        } => Owing::Join(OwedJoin {
            turn,
            message_ids,
            session,
        }),
        StoredOwing::Interrupt { turn } => Owing::Interrupt(OwedInterrupt { turn }),
        StoredOwing::Clear { clear_id, session } => Owing::Clear(OwedClear { clear_id, session }),
        StoredOwing::Stop {
            reason,
            requester,
            cause,
        } => Owing::Stop(OwedStop {
            reason,
            requester: requester.map(|(project_id, session)| Requester {
                project_id,
                session,
            }),
            cause,
        }),
        StoredOwing::End { cause } => Owing::End(OwedEnd {
            cause: EndCause::try_from(cause).map_err(|e| corrupt(format!("end cause: {e}")))?,
        }),
    })
}

fn owed_of(stored: StoredOwed) -> Result<Owed, ProjectionError> {
    Ok(Owed {
        sequence: stored.sequence,
        item: owing(stored.item)?,
        held: stored.held,
        attempts: stored.attempts,
    })
}

fn body<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn owed_doc(run: &str, owed: &Owed, ended: bool) -> Op {
    let key = if ended {
        format!("{run}/end")
    } else {
        format!("{run}/{:020}", owed.sequence)
    };
    Op::Put(Doc {
        collection: "owed",
        key,
        index: vec![
            Cell::Text(run.to_string()),
            Cell::Integer(i64::try_from(owed.sequence).unwrap_or(i64::MAX)),
            Cell::Integer(i64::from(ended)),
        ],
        body: body(&StoredOwed {
            sequence: owed.sequence,
            held: owed.held,
            attempts: owed.attempts,
            item: stored(&owed.item),
        }),
    })
}

/// The operations that make the projection say what `run` (the run stream rooted at `root`)
/// now holds: its rows replaced, or, for a run the feed no longer holds, deleted.
pub(crate) fn ops_for(root: &[u8], run: Option<&Run>) -> Vec<Op> {
    let name = hex::encode(root);
    let mut ops = vec![Op::DeleteWhere {
        collection: "owed",
        column: "run",
        equals: Cell::Text(name.clone()),
    }];
    let Some(run) = run else {
        ops.push(Op::Delete {
            collection: "runs",
            key: name,
        });
        return ops;
    };
    for (sequence, item) in &run.owed {
        let owed = Owed {
            sequence: *sequence,
            item: item.clone(),
            held: run.held.contains(sequence),
            attempts: run.attempts.get(sequence).copied().unwrap_or(0),
        };
        ops.push(owed_doc(&name, &owed, false));
    }
    if let Some(end) = &run.ended {
        ops.push(owed_doc(&name, end, true));
    }
    ops.push(Op::Put(Doc {
        collection: "runs",
        key: name,
        index: Vec::new(),
        body: body(&StoredRun {
            face: run.face.map(i32::from),
            open: run.open.clone(),
            sessions: run
                .sessions
                .iter()
                .map(|(at, s)| (*at, s.clone()))
                .collect(),
            shapes: run.shapes.iter().map(|(at, s)| (*at, stored(s))).collect(),
            held: run.held.iter().copied().collect(),
            attempts: run.attempts.iter().map(|(at, n)| (*at, *n)).collect(),
        }),
    }));
    ops
}

/// The runs the documents hold, by run stream root.
pub(crate) fn restore(docs: Vec<Doc>) -> Result<BTreeMap<Vec<u8>, Run>, ProjectionError> {
    let mut runs: BTreeMap<Vec<u8>, Run> = BTreeMap::new();
    for doc in docs.iter().filter(|doc| doc.collection == "runs") {
        let root = hex::decode(&doc.key).map_err(|e| corrupt(format!("run key: {e}")))?;
        let stored: StoredRun =
            serde_json::from_slice(&doc.body).map_err(|e| corrupt(format!("run body: {e}")))?;
        let mut run = Run {
            face: stored
                .face
                .map(|face| Face::try_from(face).map_err(|e| corrupt(format!("face: {e}"))))
                .transpose()?,
            open: stored.open,
            sessions: stored.sessions.into_iter().collect(),
            held: stored.held.into_iter().collect::<BTreeSet<u64>>(),
            attempts: stored.attempts.into_iter().collect(),
            ..Run::default()
        };
        for (at, shape) in stored.shapes {
            run.shapes.insert(at, owing(shape)?);
        }
        runs.insert(root, run);
    }
    for doc in docs.iter().filter(|doc| doc.collection == "owed") {
        let Some(Cell::Text(name)) = doc.index.first() else {
            return Err(corrupt("an owed row without its run"));
        };
        let root = hex::decode(name).map_err(corrupt)?;
        let ended = matches!(doc.index.get(2), Some(Cell::Integer(1)));
        let owed = owed_of(serde_json::from_slice(&doc.body).map_err(corrupt)?)?;
        let run = runs.entry(root).or_default();
        if ended {
            run.ended = Some(owed);
        } else {
            run.owed.insert(owed.sequence, owed.item);
        }
    }
    Ok(runs)
}

/// What a run owes after `after`, from its rows (a turn prep's query): the run's end alone
/// when it ended, else the items past `after` oldest first, each with its held mark and count.
pub(crate) fn queried(
    rows: Vec<Doc>,
    ended: Vec<Doc>,
    after: u64,
) -> Result<Vec<Owed>, ProjectionError> {
    let past = |sequence: u64| after == 0 || sequence > after;
    if let Some(end) = ended.into_iter().next() {
        let end = owed_of(serde_json::from_slice(&end.body).map_err(corrupt)?)?;
        return Ok(past(end.sequence).then_some(end).into_iter().collect());
    }
    let mut owed = Vec::new();
    for row in rows {
        let item = owed_of(serde_json::from_slice(&row.body).map_err(corrupt)?)?;
        if past(item.sequence) {
            owed.push(item);
        }
    }
    owed.sort_by_key(|item| item.sequence);
    Ok(owed)
}
