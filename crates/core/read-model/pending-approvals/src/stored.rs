//! The pending approvals' rows: one document per run stream holding the asks the run has, and
//! the one it last changed, written with the fold that changed them, so a start restores the
//! index instead of refolding every run. A change of what is stored bumps [`SCHEMA`]: the
//! projection is cleared and refolded.

use angzarr_embedded::Timestamp;
use projection_ports::{Collection, Doc, Op, ProjectionError, Shape};
use runs::{ApprovalOption, OptionKind, Requester as SessionRef};
use serde::{Deserialize, Serialize};

use crate::{ApprovalIndex, ApprovalRow, State};

/// The pending approvals' schema generation.
pub(crate) const SCHEMA: u32 = 1;

const RUNS: Collection = Collection {
    name: "runs",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[RUNS],
};

#[derive(Serialize, Deserialize)]
struct StoredRun {
    asks: Vec<(String, StoredRow)>,
    last: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredRow {
    uid: String,
    name: String,
    ask_id: String,
    child: Option<(String, String)>,
    child_name: String,
    root: Option<(String, String)>,
    root_name: String,
    run: String,
    engine: String,
    tool_name: String,
    input_excerpt: String,
    engine_request_id: String,
    options: Vec<(String, i32, String, String, String)>,
    timeout_seconds: u32,
    ask_time: Option<(i64, i32)>,
    state: u8,
    option: String,
    option_kind: String,
    message: String,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "pending-approvals".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn reference(who: &SessionRef) -> (String, String) {
    (who.project_id.clone(), who.session.clone())
}

fn stored(row: &ApprovalRow) -> StoredRow {
    StoredRow {
        uid: row.uid.clone(),
        name: row.name.clone(),
        ask_id: row.ask_id.clone(),
        child: row.child.as_ref().map(reference),
        child_name: row.child_name.clone(),
        root: row.root.as_ref().map(reference),
        root_name: row.root_name.clone(),
        run: row.run.clone(),
        engine: row.engine.clone(),
        tool_name: row.tool_name.clone(),
        input_excerpt: row.input_excerpt.clone(),
        engine_request_id: row.engine_request_id.clone(),
        options: row
            .options
            .iter()
            .map(|o| {
                (
                    o.id.clone(),
                    i32::from(o.kind),
                    o.label.clone(),
                    o.rule.clone(),
                    o.engine_option_id.clone(),
                )
            })
            .collect(),
        timeout_seconds: row.timeout_seconds,
        ask_time: row.ask_time.map(|at| (at.seconds, at.nanos)),
        state: match row.state {
            State::Waiting => 0,
            State::Answered => 1,
            State::Expired => 2,
            State::Withdrawn => 3,
        },
        option: row.option.clone(),
        option_kind: row.option_kind.clone(),
        message: row.message.clone(),
    }
}

fn requester((project_id, session): (String, String)) -> SessionRef {
    SessionRef {
        project_id,
        session,
    }
}

fn row_of(stored: StoredRow) -> Result<ApprovalRow, ProjectionError> {
    let mut options = Vec::new();
    for (id, kind, label, rule, engine_option_id) in stored.options {
        options.push(ApprovalOption {
            id,
            kind: OptionKind::try_from(kind).map_err(|e| corrupt(format!("option kind {e}")))?,
            label,
            rule,
            engine_option_id,
        });
    }
    Ok(ApprovalRow {
        uid: stored.uid,
        name: stored.name,
        ask_id: stored.ask_id,
        child: stored.child.map(requester),
        child_name: stored.child_name,
        root: stored.root.map(requester),
        root_name: stored.root_name,
        run: stored.run,
        engine: stored.engine,
        tool_name: stored.tool_name,
        input_excerpt: stored.input_excerpt,
        engine_request_id: stored.engine_request_id,
        options,
        timeout_seconds: stored.timeout_seconds,
        ask_time: stored
            .ask_time
            .map(|(seconds, nanos)| Timestamp { seconds, nanos }),
        state: match stored.state {
            0 => State::Waiting,
            1 => State::Answered,
            2 => State::Expired,
            3 => State::Withdrawn,
            other => return Err(corrupt(format!("state {other}"))),
        },
        option: stored.option,
        option_kind: stored.option_kind,
        message: stored.message,
    })
}

/// The operations that make the projection say what `index` holds of the runs a fold touched.
pub(crate) fn changes(index: &ApprovalIndex) -> Vec<Op> {
    index
        .dirty
        .iter()
        .map(|root| {
            let key = hex::encode(root);
            let asks: Vec<(String, StoredRow)> = index
                .rows
                .iter()
                .filter(|((run, _), _)| run == root)
                .map(|((_, request), row)| (request.clone(), stored(row)))
                .collect();
            let last = index.last.get(root).cloned();
            if asks.is_empty() && last.is_none() {
                return Op::Delete {
                    collection: "runs",
                    key,
                };
            }
            Op::Put(Doc {
                collection: "runs",
                key,
                index: Vec::new(),
                body: serde_json::to_vec(&StoredRun { asks, last }).unwrap_or_default(),
            })
        })
        .collect()
}

/// Rebuild `index` from the documents the projection holds.
pub(crate) fn restore(index: &mut ApprovalIndex, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in docs {
        let root = hex::decode(&doc.key).map_err(corrupt)?;
        let stored: StoredRun = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        for (request, row) in stored.asks {
            index.rows.insert((root.clone(), request), row_of(row)?);
        }
        if let Some(last) = stored.last {
            index.last.insert(root, last);
        }
    }
    Ok(())
}
