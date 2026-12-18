//! The board's rows: each stream's fold is a document, written with the fold that made it, so a
//! start restores the board instead of refolding every session and run stream.
//!
//! Two collections, keyed by the stream root's text:
//!
//! - `sessions`: the session's folded state (its state message's bytes), with what the state does
//!   not keep: the children admitted, its own launch, the clears asked and not handed, every
//!   incarnation's end, and the titler attempts handed. Its last end is the last of its ends.
//! - `runs`: the run's folded state (its state message's bytes), with the turns it ended, how its
//!   last turn failed, the words its end was recorded with and its first prompt.
//!
//! A change of what is stored bumps [`SCHEMA`], which also follows the shape of the run state
//! ([`runs::ANCHOR_SCHEMA`]); the shape also names the state types, so a state package bumped by
//! a change of a fold clears the projection: the projection is cleared and refolded, never upcast.

use angzarr_embedded::{Any, Payload};
use projection_ports::{Collection, Doc, Op, ProjectionError, Shape, StateType};
use prost::Message;
use runs::{RunEvent, RunState, TurnFailureClass};
use serde::{Deserialize, Serialize};
use sessions::{
    AgentLaunched, IncarnationEnded, SessionAggregate, SessionEvent, SessionRef, SessionState,
};

use crate::{Admission, Board, EndedTurn, Interruption, RunFold, SessionFold, TurnFailure};

/// The generation of what the board stores itself; the stored shape's number is this and the run
/// state's.
const LAYOUT: u32 = 3;

/// The board's schema generation.
pub(crate) const SCHEMA: u32 = LAYOUT * 100 + runs::ANCHOR_SCHEMA;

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
    state_types: &[
        StateType(SessionState::wire_type_name),
        StateType(RunState::wire_type_name),
    ],
    collections: &[SESSIONS, RUNS],
};

#[derive(Serialize, Deserialize)]
struct StoredAdmission {
    project_id: String,
    session: String,
    child_root: String,
    output_dir: String,
    depth: u32,
}

#[derive(Serialize, Deserialize)]
struct StoredSession {
    /// The state message's bytes, hex.
    state: String,
    admitted: Vec<StoredAdmission>,
    /// The `AgentLaunched` event of its own launch, as an `Any`'s bytes, hex.
    own_launch: Option<String>,
    clears: Vec<String>,
    /// Each `IncarnationEnded` event, as an `Any`'s bytes, hex.
    ends: Vec<String>,
    title_handed: Vec<(String, u32)>,
}

#[derive(Serialize, Deserialize)]
struct StoredInterruption {
    by: Option<(String, String)>,
    cause: String,
    output: String,
}

#[derive(Serialize, Deserialize)]
struct StoredTurn {
    turn: u64,
    message_ids: Vec<String>,
    failed: bool,
    interruption: Option<StoredInterruption>,
}

#[derive(Serialize, Deserialize)]
struct StoredRun {
    /// The state message's bytes, hex.
    state: String,
    ended_turns: Vec<StoredTurn>,
    /// The class's wire number, and the engine's words.
    last_failure: Option<(i32, String)>,
    end_detail: String,
    end_code: String,
    end_args: Vec<(String, String)>,
    first_prompt: Option<String>,
    /// The enqueue's launch spec as its wire bytes, hex.
    spec: Option<String>,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "daemon-board".to_string(),
        ext_err_txt: why.to_string(),
    }
}

fn body<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn event_hex(event: &SessionEvent) -> String {
    hex::encode(event.to_any().encode_to_vec())
}

fn event_of(text: &str) -> Result<SessionEvent, ProjectionError> {
    let bytes = hex::decode(text).map_err(corrupt)?;
    let any = Any::decode(bytes.as_slice()).map_err(corrupt)?;
    SessionEvent::from_any(&any).map_err(corrupt)
}

/// A launch spec as the domain's own wire form for it: a `RunEnqueued` carrying it, packed and
/// encoded (hex).
fn spec_hex(spec: runs::LaunchSpec) -> String {
    hex::encode(
        RunEvent::RunEnqueued(runs::RunEnqueued {
            spec: Some(spec),
            mode: runs::RunMode::OneShot,
            grant: None,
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
    )
}

/// The launch spec a row's text holds.
fn spec_of(text: &str) -> Result<Option<runs::LaunchSpec>, ProjectionError> {
    let any = Any::decode(hex::decode(text).map_err(corrupt)?.as_slice()).map_err(corrupt)?;
    match RunEvent::from_any(&any).map_err(corrupt)? {
        RunEvent::RunEnqueued(enqueued) => Ok(enqueued.spec),
        other => Err(corrupt(format!("a spec row holds {other:?}"))),
    }
}

fn session_doc(root: &str, session: &SessionFold) -> Op {
    let stored = StoredSession {
        state: hex::encode(session.aggregate.state().to_wire_bytes()),
        admitted: session
            .admitted
            .iter()
            .map(|admission| StoredAdmission {
                project_id: admission.child.project_id.clone(),
                session: admission.child.session.clone(),
                child_root: admission.child_root.clone(),
                output_dir: admission.output_dir.clone(),
                depth: admission.depth,
            })
            .collect(),
        own_launch: session.own_launch.as_ref().map(|launch| {
            event_hex(&SessionEvent::AgentLaunched(AgentLaunched {
                launch: Some(launch.clone()),
                ..AgentLaunched::default()
            }))
        }),
        clears: session.clears.clone(),
        ends: session
            .ends
            .iter()
            .map(|ended| event_hex(&SessionEvent::IncarnationEnded(ended.clone())))
            .collect(),
        title_handed: session.title_handed.iter().cloned().collect(),
    };
    Op::Put(Doc {
        collection: "sessions",
        key: root.to_string(),
        index: Vec::new(),
        body: body(&stored),
    })
}

fn run_doc(root: &str, run: &RunFold) -> Op {
    let stored = StoredRun {
        state: hex::encode(run.state.to_wire_bytes()),
        ended_turns: run
            .ended_turns
            .iter()
            .map(|turn| StoredTurn {
                turn: turn.turn,
                message_ids: turn.message_ids.clone(),
                failed: turn.failed,
                interruption: turn.interruption.as_ref().map(|cut| StoredInterruption {
                    by: cut.by.clone(),
                    cause: cut.cause.clone(),
                    output: cut.output.clone(),
                }),
            })
            .collect(),
        last_failure: run
            .last_failure
            .as_ref()
            .map(|failure| (i32::from(failure.class), failure.detail.clone())),
        end_detail: run.end_detail.clone(),
        end_code: run.end_code.clone(),
        end_args: run.end_args.clone(),
        first_prompt: run.first_prompt.clone(),
        spec: run.spec.clone().map(spec_hex),
    };
    Op::Put(Doc {
        collection: "runs",
        key: root.to_string(),
        index: Vec::new(),
        body: body(&stored),
    })
}

/// The operations that make the projection say what `board` holds of what changed since the last
/// commit.
pub(crate) fn changes(board: &Board) -> Vec<Op> {
    let mut ops = Vec::new();
    for root in &board.dirty.sessions {
        ops.push(match board.sessions.get(root) {
            Some(session) => session_doc(root, session),
            None => Op::Delete {
                collection: "sessions",
                key: root.clone(),
            },
        });
    }
    for root in &board.dirty.runs {
        ops.push(match board.runs.get(root) {
            Some(run) => run_doc(root, run),
            None => Op::Delete {
                collection: "runs",
                key: root.clone(),
            },
        });
    }
    ops
}

fn session_of(doc: &Doc) -> Result<SessionFold, ProjectionError> {
    let stored: StoredSession = serde_json::from_slice(&doc.body).map_err(corrupt)?;
    let state = hex::decode(&stored.state).map_err(corrupt)?;
    let state = SessionState::from_wire_bytes(&state).map_err(corrupt)?;
    let mut ends = Vec::new();
    for text in &stored.ends {
        match event_of(text)? {
            SessionEvent::IncarnationEnded(ended) => ends.push(ended),
            _ => return Err(corrupt("an end that is no incarnation's end")),
        }
    }
    let own_launch = match stored.own_launch {
        Some(text) => match event_of(&text)? {
            SessionEvent::AgentLaunched(launched) => launched.launch,
            _ => return Err(corrupt("a launch that is no agent's launch")),
        },
        None => None,
    };
    Ok(SessionFold {
        aggregate: sessions::adapters::Session(SessionAggregate::from_state(state)),
        admitted: stored
            .admitted
            .into_iter()
            .map(|admission| Admission {
                child: SessionRef {
                    project_id: admission.project_id,
                    session: admission.session,
                },
                child_root: admission.child_root,
                output_dir: admission.output_dir,
                depth: admission.depth,
            })
            .collect(),
        own_launch,
        clears: stored.clears,
        last_end: ends
            .last()
            .map(|ended: &IncarnationEnded| (ended.incarnation, ended.cause.clone())),
        ends,
        title_handed: stored.title_handed.into_iter().collect(),
    })
}

fn run_of(doc: &Doc) -> Result<RunFold, ProjectionError> {
    let stored: StoredRun = serde_json::from_slice(&doc.body).map_err(corrupt)?;
    let state = hex::decode(&stored.state).map_err(corrupt)?;
    let last_failure = match stored.last_failure {
        Some((class, detail)) => Some(TurnFailure {
            class: TurnFailureClass::try_from(class)
                .map_err(|_| corrupt("an unknown failure class"))?,
            detail,
        }),
        None => None,
    };
    Ok(RunFold {
        state: RunState::from_wire_bytes(&state).map_err(corrupt)?,
        ended_turns: stored
            .ended_turns
            .into_iter()
            .map(|turn| EndedTurn {
                turn: turn.turn,
                message_ids: turn.message_ids,
                failed: turn.failed,
                interruption: turn.interruption.map(|cut| Interruption {
                    by: cut.by,
                    cause: cut.cause,
                    output: cut.output,
                }),
            })
            .collect(),
        last_failure,
        end_detail: stored.end_detail,
        end_code: stored.end_code,
        end_args: stored.end_args,
        first_prompt: stored.first_prompt,
        spec: stored
            .spec
            .map(|text| spec_of(&text))
            .transpose()?
            .flatten(),
    })
}

/// Rebuild `board` from the documents the projection holds.
pub(crate) fn restore(board: &mut Board, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in &docs {
        match doc.collection {
            "sessions" => {
                board.sessions.insert(doc.key.clone(), session_of(doc)?);
            }
            "runs" => {
                board.runs.insert(doc.key.clone(), run_of(doc)?);
            }
            _ => {}
        }
    }
    Ok(())
}
