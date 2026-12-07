//! ctxloom's own defaults, as the bottom layer of the graph (`default`): a
//! value no layer says is attributed to the default layer by the graph itself,
//! never by a label put on a constant.
//!
//! What the defaults hold is derived from what the layers above say and from
//! what the adapters declare: the generation this build writes, each declared engine's block (its `command`, its
//! `approval_timeout`, its `session_home`, the first credential type it
//! declares as `auth.use`), the host runtime, and, for each agent, the engine
//! it runs on where no layer binds one, with that engine's default
//! `permissions` document where no layer writes one.

use tidemark_files::Value;

use super::declared::{Declared, DEFAULT_ENGINE};
use super::value_ops::{map, text};

/// How long an ask waits for an answer when no layer says (OD-41), as the
/// config's grammar writes it.
pub const APPROVAL_TIMEOUT: &str = "5m";

/// The session home an agent runs in when no layer says.
pub const SESSION_HOME: &str = "session";

/// The runtime an agent runs in when no layer says.
pub const RUNTIME: &str = "host";

/// The program `engine` runs when no layer names one: claude's is `claude`;
/// every other engine's is its own name.
pub fn command(engine: &str) -> String {
    match engine {
        DEFAULT_ENGINE => "claude".to_string(),
        other => other.to_string(),
    }
}

/// The permissions document an agent that writes none for `engine` runs on:
/// for claude-code, `{defaultMode: acceptEdits}`, the mode ctxloom has
/// always started claude in (a design call of the passthrough, rulings
/// 133-139 leave the default unsaid: kept so an agent with no block runs as
/// before); no other engine has one. A document an agent writes replaces it
/// whole: the default is laid only where no layer writes one.
pub fn permissions(engine: &str) -> Option<Value> {
    (engine == DEFAULT_ENGINE).then(|| map([("defaultMode", text("acceptEdits"))]))
}

/// The default layer over `said`, the layers' merged document without it.
pub fn of(said: &Value, declared: &Declared) -> Value {
    let engines: Vec<(String, Value)> = declared
        .engines
        .iter()
        .map(|engine| {
            let mut block = vec![
                ("command".to_string(), text(&command(&engine.name))),
                ("approval_timeout".to_string(), text(APPROVAL_TIMEOUT)),
                ("session_home".to_string(), text(SESSION_HOME)),
            ];
            if let Some(default) = engine.default_auth() {
                block.push(("auth".to_string(), map([("use", text(default))])));
            }
            (engine.name.clone(), Value::Map(block))
        })
        .collect();
    let mut tree = vec![
        (
            "schema_version".to_string(),
            Value::Int(i64::from(super::CURRENT)),
        ),
        ("engines".to_string(), Value::Map(engines)),
        ("runtime".to_string(), map([("use", text(RUNTIME))])),
    ];
    if let Some(Value::Map(agents)) = said.entry("agents") {
        let bound: Vec<(String, Value)> = agents
            .iter()
            .filter_map(|(name, binding)| Some((name.clone(), engine_of(name, binding)?)))
            .collect();
        if !bound.is_empty() {
            tree.push(("agents".to_string(), Value::Map(bound)));
        }
    }
    Value::Map(tree)
}

/// What the defaults say of one agent's `engine`: the engine it is on where
/// no layer binds one, and that engine's default permissions where no layer
/// writes them. None where nothing is to say.
fn engine_of(_agent: &str, binding: &Value) -> Option<Value> {
    let engine = binding.entry("engine");
    let said = engine
        .and_then(|e| e.entry("use"))
        .and_then(Value::text)
        .filter(|name| !name.is_empty());
    let on = said.clone().unwrap_or_else(|| DEFAULT_ENGINE.to_string());
    let written = engine
        .and_then(|e| e.entry(&on))
        .and_then(|block| block.entry("permissions"))
        .is_some();
    let mut entries = Vec::new();
    if said.is_none() {
        entries.push(("use".to_string(), text(&on)));
    }
    if let Some(document) = permissions(&on).filter(|_| !written) {
        entries.push((on, map([("permissions", document)])));
    }
    (!entries.is_empty()).then(|| map([("engine", Value::Map(entries))]))
}

#[cfg(test)]
#[path = "defaults.test.rs"]
mod tests;
