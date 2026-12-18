//! The timelines' rows: each entry of a session's timeline is a document, written with the fold
//! that made it, so a start restores the timelines instead of refolding every session and run.
//!
//! Three collections. `entries` holds one document per entry (the `LogEntry` as protobuf, its
//! session, arrival number `n` and instant in index columns): an entry never changes once made, so
//! a fold writes only the entries it added.
//! `sessions` holds how many entries each session has received (what the next `n` and `seq`
//! follow) and what its transcript's lines add up to. Nothing is evicted: every entry is a row
//! until its session is forgotten. `runs` holds one
//! document per run stream: the session it belongs to, its transcript's fold (how far each run
//! stream was folded, so a page handed again makes no second entry) and the asks it opened.
//!
//! A change of what is stored bumps [`SCHEMA`]: the projection is cleared and refolded, never
//! upcast.

use angzarr_embedded::Timestamp;
use daemon_proto::v1::LogEntry;
use projection_ports::{
    Cell, Collection, ColumnKind, Doc, IndexColumn, Op, ProjectionError, Shape,
};
use prost::Message;
use serde::{Deserialize, Serialize};
use session_index::Projection;

use crate::{Entry, LogIndex, Timeline};

/// The log's schema generation.
pub(crate) const SCHEMA: u32 = 3;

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
        IndexColumn {
            name: "seconds",
            kind: ColumnKind::Integer,
        },
        IndexColumn {
            name: "nanos",
            kind: ColumnKind::Integer,
        },
    ],
};

const SESSIONS: Collection = Collection {
    name: "sessions",
    index: &[],
};

const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[ENTRIES, SESSIONS, RUNS],
};

#[derive(Serialize, Deserialize)]
struct StoredSession {
    received: u64,
    /// What the transcript's lines add up to: how many, what they print as, the newest one's
    /// instant and the context epoch.
    lines: u64,
    printed: u64,
    last: Option<(i64, i32)>,
    epoch: u32,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    /// The session the run belongs to, as its stable id.
    session: Option<String>,
    /// The transcript's fold: entries made, and the page each run stream was folded to (by root,
    /// hex).
    transcript: Option<(u64, Vec<(String, u64)>)>,
    /// The asks the run opened: request id, the session asked of and the ask's name.
    asks: Vec<(String, String, String)>,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "session-log".to_string(),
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

/// The operations that make the projection say what `index` holds of what changed since the last
/// commit.
pub(crate) fn changes(index: &LogIndex) -> Vec<Op> {
    let dirty = &index.dirty;
    let mut ops = Vec::new();
    for session in &dirty.dropped {
        ops.push(Op::DeleteWhere {
            collection: "entries",
            column: "session",
            equals: Cell::Text(session.clone()),
        });
        ops.push(Op::Delete {
            collection: "sessions",
            key: session.clone(),
        });
    }
    for (session, n) in &dirty.entries {
        let entry = index
            .sessions
            .get(session)
            .and_then(|timeline| timeline.entries.iter().find(|entry| entry.n == *n));
        if let Some(entry) = entry {
            ops.push(Op::Put(Doc {
                collection: "entries",
                key: entry_key(session, *n),
                index: vec![
                    Cell::Text(session.clone()),
                    integer(*n),
                    Cell::Integer(entry.time.seconds),
                    Cell::Integer(i64::from(entry.time.nanos)),
                ],
                body: entry.log.encode_to_vec(),
            }));
        }
    }
    for session in &dirty.sessions {
        if let Some(timeline) = index.sessions.get(session) {
            ops.push(Op::Put(Doc {
                collection: "sessions",
                key: session.clone(),
                index: Vec::new(),
                body: body(&StoredSession {
                    received: timeline.received,
                    lines: timeline.lines,
                    printed: timeline.printed,
                    last: timeline.last.map(|at| (at.seconds, at.nanos)),
                    epoch: timeline.epoch,
                }),
            }));
        }
    }
    for root in &dirty.runs {
        ops.push(run_op(index, root));
    }
    ops
}

/// The run stream `root`'s document, or its deletion once nothing of it is held.
fn run_op(index: &LogIndex, root: &[u8]) -> Op {
    let name = hex::encode(root);
    let session = index.run_sessions.get(root).cloned();
    let transcript = index.transcripts.get(root).map(|projection| {
        (
            projection.entries(),
            projection
                .high_water()
                .map(|(run, at)| (hex::encode(run), at))
                .collect(),
        )
    });
    let asks: Vec<(String, String, String)> = index
        .asks
        .iter()
        .filter(|((run, _), _)| run == root)
        .map(|((_, request), (asked, ask))| (request.clone(), asked.clone(), ask.clone()))
        .collect();
    if session.is_none() && transcript.is_none() && asks.is_empty() {
        return Op::Delete {
            collection: "runs",
            key: name,
        };
    }
    Op::Put(Doc {
        collection: "runs",
        key: name,
        index: Vec::new(),
        body: body(&StoredRun {
            session,
            transcript,
            asks,
        }),
    })
}

/// Rebuild `index` from the documents the projection holds.
pub(crate) fn restore(index: &mut LogIndex, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in docs.iter().filter(|doc| doc.collection == "sessions") {
        let stored: StoredSession = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        index.sessions.insert(
            doc.key.clone(),
            Timeline {
                entries: Vec::new(),
                received: stored.received,
                lines: stored.lines,
                printed: stored.printed,
                last: stored
                    .last
                    .map(|(seconds, nanos)| Timestamp { seconds, nanos }),
                epoch: stored.epoch,
            },
        );
    }
    for doc in docs.iter().filter(|doc| doc.collection == "entries") {
        let (
            Some(Cell::Text(session)),
            Some(Cell::Integer(n)),
            Some(Cell::Integer(seconds)),
            Some(Cell::Integer(nanos)),
        ) = (
            doc.index.first(),
            doc.index.get(1),
            doc.index.get(2),
            doc.index.get(3),
        )
        else {
            return Err(corrupt("an entry row without its columns"));
        };
        let log = LogEntry::decode(doc.body.as_slice()).map_err(corrupt)?;
        let timeline = index
            .sessions
            .get_mut(session)
            .ok_or_else(|| corrupt("an entry of a session the rows do not hold"))?;
        timeline.entries.push(Entry {
            n: u64::try_from(*n).map_err(corrupt)?,
            time: Timestamp {
                seconds: *seconds,
                nanos: i32::try_from(*nanos).map_err(corrupt)?,
            },
            log,
        });
    }
    // Arrival order within an instant is `n`, and a timeline is in time order, ties by arrival.
    for timeline in index.sessions.values_mut() {
        timeline
            .entries
            .sort_by_key(|entry| (entry.time.seconds, entry.time.nanos, entry.n));
    }
    for doc in docs.iter().filter(|doc| doc.collection == "runs") {
        let root = hex::decode(&doc.key).map_err(corrupt)?;
        let stored: StoredRun = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        if let Some(session) = stored.session {
            index.run_sessions.insert(root.clone(), session);
        }
        if let Some((entries, high_water)) = stored.transcript {
            let high_water = high_water
                .into_iter()
                .map(|(run, at)| hex::decode(run).map(|run| (run, at)))
                .collect::<Result<Vec<_>, _>>()
                .map_err(corrupt)?;
            index
                .transcripts
                .insert(root.clone(), Projection::restored(entries, high_water));
        }
        for (request, session, ask) in stored.asks {
            index.asks.insert((root.clone(), request), (session, ask));
        }
    }
    Ok(())
}
