//! The pending messages' rows: what each session was sent and what has settled it, kept in the
//! model's own projection so a start restores it instead of refolding every session and run.
//!
//! Three collections. `sessions` holds a document per session (closed or open, and the ids a
//! delivery named before the message arrived). `messages` holds a row per message sent, in the
//! order sent, with whether it was delivered and whether it is still unsettled: the rows a turn
//! prep reads. `runs` holds what each run stream recorded fed. The bodies are JSON of the types
//! below, derived data under a schema number: a change of them bumps [`SCHEMA`] and the
//! projection is cleared and refolded, never upcast.

use std::collections::{BTreeMap, BTreeSet};

use projection_ports::{
    Cell, Collection, ColumnKind, Doc, IndexColumn, Op, ProjectionError, Shape,
};
use serde::{Deserialize, Serialize};
use sessions::{Delivery, SenderTurn, SessionRef};

use crate::{Carried, Inbound, PendingMessage};

pub(crate) const SCHEMA: u32 = 1;

pub(crate) const SESSIONS: Collection = Collection {
    name: "sessions",
    index: &[IndexColumn {
        name: "session",
        kind: ColumnKind::Text,
    }],
};

pub(crate) const MESSAGES: Collection = Collection {
    name: "messages",
    index: &[
        IndexColumn {
            name: "session",
            kind: ColumnKind::Text,
        },
        IndexColumn {
            name: "ord",
            kind: ColumnKind::Integer,
        },
        IndexColumn {
            name: "unsettled",
            kind: ColumnKind::Integer,
        },
    ],
};

pub(crate) const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[SESSIONS, MESSAGES, RUNS],
};

#[derive(Serialize, Deserialize)]
struct StoredSession {
    closed: bool,
    /// Ids a delivery named that no message of the session has arrived for.
    early_delivered: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredMessage {
    message_id: String,
    delivery: i32,
    text: String,
    sender: Option<(String, String)>,
    in_reply_to: Option<String>,
    sender_turn: Option<(u32, u64)>,
    delivered: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    session: String,
    ids: Vec<String>,
    ended: bool,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "pending-messages".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn body<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn text(session: &str) -> Cell {
    Cell::Text(session.to_string())
}

fn message_key(session: &str, at: usize) -> String {
    format!("{session}/{at:010}")
}

pub(crate) fn session_ops(session: &str, inbound: &Inbound) -> Op {
    Op::Put(Doc {
        collection: "sessions",
        key: session.to_string(),
        index: vec![text(session)],
        body: body(&StoredSession {
            closed: inbound.closed,
            early_delivered: inbound
                .delivered
                .difference(&inbound.sent_ids)
                .cloned()
                .collect(),
        }),
    })
}

pub(crate) fn message_op(session: &str, at: usize, inbound: &Inbound) -> Option<Op> {
    let message = inbound.sent.get(at)?;
    Some(Op::Put(Doc {
        collection: "messages",
        key: message_key(session, at),
        index: vec![
            text(session),
            Cell::Integer(i64::try_from(at).unwrap_or(i64::MAX)),
            Cell::Integer(i64::from(inbound.unsettled.contains(&message.message_id))),
        ],
        body: body(&StoredMessage {
            message_id: message.message_id.clone(),
            delivery: i32::from(message.delivery),
            text: message.text.clone(),
            sender: message
                .sender
                .as_ref()
                .map(|who| (who.project_id.clone(), who.session.clone())),
            in_reply_to: message.in_reply_to.clone(),
            sender_turn: message
                .sender_turn
                .as_ref()
                .map(|turn| (turn.incarnation, turn.turn)),
            delivered: inbound.delivered.contains(&message.message_id),
        }),
    }))
}

/// What forgets a session: its messages and its document.
pub(crate) fn drop_session(session: &str) -> [Op; 2] {
    [
        Op::DeleteWhere {
            collection: "messages",
            column: "session",
            equals: text(session),
        },
        Op::Delete {
            collection: "sessions",
            key: session.to_string(),
        },
    ]
}

/// What makes the projection say what the run stream rooted at `root` recorded (`None`: nothing).
pub(crate) fn run_op(root: &[u8], run: Option<&Carried>) -> Op {
    let key = hex::encode(root);
    match run {
        Some(run) => Op::Put(Doc {
            collection: "runs",
            key,
            index: Vec::new(),
            body: body(&StoredRun {
                session: run.session.clone(),
                ids: run.ids.iter().cloned().collect(),
                ended: run.ended,
            }),
        }),
        None => Op::Delete {
            collection: "runs",
            key,
        },
    }
}

fn message_of(stored: StoredMessage) -> Result<(PendingMessage, bool), ProjectionError> {
    let delivery =
        Delivery::try_from(stored.delivery).map_err(|e| corrupt(format!("delivery: {e}")))?;
    Ok((
        PendingMessage {
            message_id: stored.message_id,
            delivery,
            text: stored.text,
            sender: stored.sender.map(|(project_id, session)| SessionRef {
                project_id,
                session,
            }),
            in_reply_to: stored.in_reply_to,
            sender_turn: stored
                .sender_turn
                .map(|(incarnation, turn)| SenderTurn { incarnation, turn }),
        },
        stored.delivered,
    ))
}

/// A session's message rows as the messages they hold, in the order sent.
pub(crate) fn messages_of(rows: Vec<Doc>) -> Result<Vec<PendingMessage>, ProjectionError> {
    rows.into_iter()
        .map(|row| {
            let stored: StoredMessage = serde_json::from_slice(&row.body).map_err(corrupt)?;
            message_of(stored).map(|(message, _)| message)
        })
        .collect()
}

/// Whether the session's document says it is closed.
pub(crate) fn closed(doc: &Doc) -> Result<bool, ProjectionError> {
    let stored: StoredSession = serde_json::from_slice(&doc.body).map_err(corrupt)?;
    Ok(stored.closed)
}

/// What the documents hold: each session's inbound state, and each run stream's record.
pub(crate) type Restored = (BTreeMap<String, Inbound>, BTreeMap<Vec<u8>, Carried>);

pub(crate) fn restore(docs: Vec<Doc>) -> Result<Restored, ProjectionError> {
    let mut sessions: BTreeMap<String, Inbound> = BTreeMap::new();
    let mut runs: BTreeMap<Vec<u8>, Carried> = BTreeMap::new();
    for doc in docs.iter().filter(|doc| doc.collection == "sessions") {
        let stored: StoredSession = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        let inbound = sessions.entry(doc.key.clone()).or_default();
        inbound.closed = stored.closed;
        inbound.delivered.extend(stored.early_delivered);
    }
    let mut messages: Vec<(&Doc, StoredMessage)> = Vec::new();
    for doc in docs.iter().filter(|doc| doc.collection == "messages") {
        messages.push((doc, serde_json::from_slice(&doc.body).map_err(corrupt)?));
    }
    // Rows come in key order, which is the order sent within a session.
    messages.sort_by(|a, b| a.0.key.cmp(&b.0.key));
    for (doc, stored) in messages {
        let Some(Cell::Text(session)) = doc.index.first() else {
            return Err(corrupt("a message row without its session"));
        };
        let unsettled = matches!(doc.index.get(2), Some(Cell::Integer(1)));
        let (message, delivered) = message_of(stored)?;
        let inbound = sessions.entry(session.clone()).or_default();
        let id = message.message_id.clone();
        inbound
            .ords
            .entry(id.clone())
            .or_default()
            .push(inbound.sent.len());
        inbound.sent_ids.insert(id.clone());
        if delivered {
            inbound.delivered.insert(id.clone());
        }
        if unsettled {
            inbound.unsettled.insert(id);
        }
        inbound.sent.push(message);
    }
    for doc in docs.iter().filter(|doc| doc.collection == "runs") {
        let root = hex::decode(&doc.key).map_err(corrupt)?;
        let stored: StoredRun = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        runs.insert(
            root,
            Carried {
                session: stored.session,
                ids: stored.ids.into_iter().collect::<BTreeSet<String>>(),
                ended: stored.ended,
                delta: Vec::new(),
            },
        );
    }
    Ok((sessions, runs))
}
