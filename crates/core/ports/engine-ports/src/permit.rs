//! What the launch derives from a command: the names ctxloom itself sets for
//! the engine ([`owned_names`]). An `engines.<e>.env` entry sets a variable
//! (`env_apply`).
//!
//! A terminal session's own offering of the credential variables a child
//! needs, to the MCP server its engine starts, is a different thing: a carrier
//! the run sets itself (`CTXLOOM_CHILD_<NAME>`, [`carriers_for`]), read only
//! for the engine's child-credential names ([`carried`]) and never a spelling
//! a person is told of.
//!
//! Pure: the launcher applies it to the command the engine built.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Engine, EngineSettings};

/// The prefix of the carriers a terminal session offers a child's launch:
/// the run's own, set from the user's variable of the carried name.
pub const CARRIER_PREFIX: &str = "CTXLOOM_CHILD_";

/// What a launching client sends the user daemon as a child's environment
/// (D-N45): the variables of `caller` that `engine` says a child may be given
/// under `settings` ([`Engine::child_may_have`]) and the `CTXLOOM_CHILD_*`
/// carriers of a session's credentials; never the caller's own `CTXLOOM_*`
/// home and hook variables, which the daemon sets for the child.
pub fn launcher_environment(
    engine: &dyn Engine,
    settings: &EngineSettings,
    caller: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let theirs: Vec<&str> = crate::HOOK_VARIABLES
        .iter()
        .copied()
        .chain([crate::DATA_DIR_VARIABLE, crate::DELEGATION_LIMIT_VARIABLE])
        .collect();
    caller
        .iter()
        .filter(|(name, _)| {
            name.starts_with(CARRIER_PREFIX)
                || (!theirs.contains(&name.as_str()) && engine.child_may_have(settings, name))
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// The names ctxloom itself set in `command`, a command's whole environment
/// built from `caller`'s (owner ruling 78b): every name whose value is not the
/// caller's as it was passed through (the adapter computed it), and `also`,
/// the names the run set in the caller's environment before the engine saw
/// it. Derived from what was set, so it cannot drift from the adapters.
pub fn owned_names(
    caller: &BTreeMap<String, String>,
    command: &BTreeMap<String, String>,
    also: &[String],
) -> BTreeSet<String> {
    command
        .iter()
        .filter(|(name, value)| caller.get(*name) != Some(*value))
        .map(|(name, _)| name.clone())
        .chain(also.iter().cloned())
        .collect()
}

/// The carriers that offer `names` of `env` to a process the engine starts
/// (its MCP server): `CTXLOOM_CHILD_<NAME>=v` for each `name` `env` holds
/// non-empty. A primary session's claude is given them for the engine's
/// child-credential names, so a child it launches is judged and handed the
/// credential its own environment would not show. The caller picks `names`
/// (never the primary-only token); a value is only copied, never shown.
pub fn carriers_for(env: &BTreeMap<String, String>, names: &[&str]) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|name| {
            env.get(*name)
                .filter(|value| !value.is_empty())
                .map(|value| (format!("{CARRIER_PREFIX}{name}"), value.clone()))
        })
        .collect()
}

/// The carried credentials of `caller` that a child's launch may be given:
/// each `name` of `names` (the engine's child-credential variables) whose
/// carrier is set and non-empty, as `(name, value)`. Never another name.
pub fn carried(caller: &BTreeMap<String, String>, names: &[String]) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|name| {
            caller
                .get(&format!("{CARRIER_PREFIX}{name}"))
                .filter(|value| !value.is_empty())
                .map(|value| (name.clone(), value.clone()))
        })
        .collect()
}

/// The first spelling among `names` that `is_set` says holds a value: the
/// name itself, else its carrier (`CTXLOOM_CHILD_<name>`, which a child's
/// launch applies as the name). The one judgement of whether a credential is
/// held, shared by a run's evidence and by `doctor --check credentials` and doctor; a name,
/// never a value.
pub fn credential_set(names: &[String], is_set: impl Fn(&str) -> bool) -> Option<String> {
    names.iter().find_map(|name| {
        if is_set(name) {
            return Some(name.clone());
        }
        let carrier = format!("{CARRIER_PREFIX}{name}");
        is_set(&carrier).then_some(carrier)
    })
}

#[cfg(test)]
#[path = "permit.test.rs"]
mod tests;
