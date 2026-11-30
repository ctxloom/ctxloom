//! `CTXLOOM_PERMIT_<NAME>` is RETIRED (owner ruling 2026-11-27, task
//! folic-kennel; it replaced rulings 78, 78a and 78b's permits): a variable of
//! that spelling in the caller's environment reaches no engine and sets
//! nothing. What it did, an `engines.<e>.env` entry now says in the config
//! (`env_apply`). This module only RECOGNISES the spelling, so the run can say
//! it is no longer honoured and the engine never sees it, and holds what the
//! launch derives from a command: the names ctxloom itself sets for the engine
//! ([`owned_names`]).
//!
//! A terminal session's own offering of the credential variables a child
//! needs, to the MCP server its engine starts, is a different thing: a carrier
//! the run sets itself (`CTXLOOM_CHILD_<NAME>`, [`carriers_for`]), read only
//! for the engine's child-credential names ([`carried`]) and never a spelling
//! a person is told of.
//!
//! Pure: the launcher applies it to the command the engine built.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The retired prefix of a permit's name.
pub const PERMIT_PREFIX: &str = "CTXLOOM_PERMIT_";

/// The prefix of the carriers a terminal session offers a child's launch:
/// the run's own, set from the user's variable of the carried name.
pub const CARRIER_PREFIX: &str = "CTXLOOM_CHILD_";

/// What the retired permits of a caller's environment come to: nothing is
/// forwarded, ever; `retired` names each one found, in name order, for the run
/// to say.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Permits {
    /// Always empty: a permit forwards nothing (kept so a caller can see it).
    pub forwarded: BTreeMap<String, String>,
    /// The retired permits found, by the permit's name (never its value).
    pub retired: Vec<String>,
}

impl fmt::Debug for Permits {
    /// The names alone: a permit's value is a credential as often as not.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Permits")
            .field("forwarded", &self.forwarded.keys().collect::<Vec<_>>())
            .field("retired", &self.retired)
            .finish()
    }
}

/// The retired permits of `caller`: forwarded nowhere, named for the run to
/// say. `_owned` is what the launch derived ([`owned_names`]); a permit
/// replaces no name, owned or not.
pub fn permits(caller: &BTreeMap<String, String>, _owned: &BTreeSet<String>) -> Permits {
    Permits {
        forwarded: BTreeMap::new(),
        retired: caller
            .keys()
            .filter(|name| name.starts_with(PERMIT_PREFIX))
            .cloned()
            .collect(),
    }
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
/// held, shared by a run's evidence and by `auth status` and doctor; a name,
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
