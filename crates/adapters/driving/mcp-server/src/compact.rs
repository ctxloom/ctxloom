//! The compact views the MCP tools answer with. Every byte of a tool's answer
//! lands in the calling agent's context, so a tool answers what the caller
//! acts on; the full record is `ctxloom session show --format json` and the
//! daemon API, both unchanged.

use daemon_proto::v1::{ListSessionsResponse, Session};
use serde_json::{json, Map, Value};

/// A session's proto3 JSON object.
fn object(session: &Session) -> Map<String, Value> {
    match serde_json::to_value(session) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// The listed fields of the session, left out when the daemon left them out.
fn picked(session: &Session, fields: &[&str]) -> Map<String, Value> {
    let mut full = object(session);
    fields
        .iter()
        .filter_map(|field| full.remove(*field).map(|v| (field.to_string(), v)))
        .collect()
}

/// The session's state word, `STATE_UNSPECIFIED` when the daemon said none.
fn state(session: &Session) -> Value {
    object(session)
        .remove("state")
        .unwrap_or_else(|| json!("STATE_UNSPECIFIED"))
}

/// A launched child: the listing row of it.
pub(crate) fn listed_one(session: &Session) -> Value {
    row(session)
}

/// A session as a listing row.
fn row(session: &Session) -> Value {
    Value::Object(picked(
        session,
        &["name", "title", "state", "agent", "engine", "owner"],
    ))
}

/// A listing: each session as name, title, state, agent, engine and owner.
pub(crate) fn listed(response: &ListSessionsResponse) -> Value {
    let rows: Vec<Value> = response.sessions.iter().map(row).collect();
    json!({ "sessions": rows })
}

/// A close: name, state and closed.
pub(crate) fn closed(session: &Session) -> Value {
    json!({"name": session.name, "state": state(session), "closed": session.closed})
}

/// A write on a session: its name and state.
pub(crate) fn touched(session: &Session) -> Value {
    json!({"name": session.name, "state": state(session)})
}

/// The whole record as the daemon has it, less its tags unless asked.
pub(crate) fn shown(session: &Session, with_tags: bool) -> Value {
    let mut full = object(session);
    if !with_tags {
        full.remove("tags");
    }
    Value::Object(full)
}

#[cfg(test)]
#[path = "compact.test.rs"]
mod tests;
