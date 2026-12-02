//! The config file's generations, as tidemark's registry: one type per
//! generation (the document tree, stamped with that generation) and one
//! forward step between each pair. Pure and in memory: a layer is carried up
//! to [`CURRENT`] when it is read and nothing is written back.
//!
//! A step touches only the shapes its generation changed. A value of another
//! shape is left as written, for the strict decode to refuse in its own words.

use std::any::Any;
use std::sync::OnceLock;

use angzarr_yaml::Value;
use tidemark::{MigrateError, Registry};

use super::{CURRENT, OLDEST};

macro_rules! generation {
    ($($(#[$doc:meta])* $name:ident),+) => {$(
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Debug)]
        pub(super) struct $name(pub(super) Value);
    )+};
}

generation!(
    /// The document at generation 7, where Go's `config.essence_max_chars` was still read.
    Generation7,
    /// Generation 8: a companion is registered by a bare name in a list.
    Generation8,
    /// Generation 9: a companion is a mapping keyed by its name; an `env` is a name list.
    Generation9,
    /// Generation 10, the current one: an `env` is a mapping of templates.
    Generation10
);

fn stamped(mut value: Value, generation: u32) -> Value {
    *value.entry("schema_version") = Value::Scalar(generation.to_string());
    value
}

/// 7 to 8: `config.essence_max_chars` is retired; a section the key alone
/// filled leaves with it. A `config` that is not a mapping is left alone.
impl From<Generation7> for Generation8 {
    fn from(Generation7(mut value): Generation7) -> Generation8 {
        if let Some(Value::Map(entries)) = value.get_mut("config") {
            entries.retain(|(k, _)| k != "essence_max_chars");
            if entries.is_empty() {
                value.remove("config");
            }
        }
        Generation8(stamped(value, 8))
    }
}

/// 8 to 9: a companion's registration is a mapping keyed by its name (OD-9,
/// OD-10): each name of the list registered, enabled; an empty or null list
/// registers nothing.
impl From<Generation8> for Generation9 {
    fn from(Generation8(mut value): Generation8) -> Generation9 {
        match value.get("companions") {
            Some(Value::Seq(names)) => {
                let registered: Vec<(String, Value)> = names
                    .iter()
                    .filter_map(|n| n.as_str())
                    .map(|n| (n.to_string(), Value::Map(Vec::new())))
                    .collect();
                if registered.is_empty() {
                    value.remove("companions");
                } else {
                    *value.entry("companions") = Value::Map(registered);
                }
            }
            Some(Value::Null) => {
                value.remove("companions");
            }
            _ => {}
        }
        Generation9(stamped(value, 9))
    }
}

/// 9 to 10: `env` of an engine block or an agent is a mapping of templates;
/// each name of the old list is the pass-through entry it always meant. A
/// declared `distiller` agent, which titling and distilling used to find by
/// that name, is named for both in `infrastructure` (a key already written is
/// kept), so what each launches is unchanged.
///
/// LOAD-BEARING: this step is pure and loses nothing (a name N becomes
/// `N: "${env:N}"`, exactly the old meaning), so a read of any older layer is
/// safe and never touches the file.
impl From<Generation9> for Generation10 {
    fn from(Generation9(mut value): Generation9) -> Generation10 {
        for section in ["engines", "agents"] {
            if let Some(Value::Map(blocks)) = value.get_mut(section) {
                for (_, block) in blocks.iter_mut() {
                    pass_through_env(block);
                }
            }
        }
        name_distiller(&mut value);
        Generation10(stamped(value, 10))
    }
}

/// The agent the infrastructure functions were hard-wired to.
const DISTILLER: &str = "distiller";

/// Name a declared `distiller` agent for each infrastructure function that
/// does not name one; with none declared, nothing is written.
fn name_distiller(value: &mut Value) {
    let declared = matches!(value.get("agents"), Some(agents) if agents.get(DISTILLER).is_some());
    if !declared {
        return;
    }
    let infrastructure = value.entry("infrastructure");
    if !matches!(infrastructure, Value::Map(_)) {
        *infrastructure = Value::Map(Vec::new());
    }
    for function in super::schema::INFRASTRUCTURE {
        if infrastructure.get(function).is_none() {
            *infrastructure.entry(function) = Value::Scalar(DISTILLER.to_string());
        }
    }
}

/// Rewrite one block's `env` list of names as pass-through templates.
fn pass_through_env(block: &mut Value) {
    let Some(env) = block.get_mut("env") else {
        return;
    };
    let Value::Seq(names) = env else { return };
    if !names.iter().all(|n| matches!(n, Value::Scalar(_))) {
        return;
    }
    let entries: Vec<(String, Value)> = names
        .iter()
        .filter_map(|n| n.as_str())
        .map(|n| (n.to_string(), Value::Scalar(format!("${{env:{n}}}"))))
        .collect();
    *env = Value::Map(entries);
}

/// The registry of [`OLDEST`] to [`CURRENT`]: one forward step per
/// generation, checked when it is built.
pub(super) fn registry() -> &'static Registry<Generation10> {
    static REGISTRY: OnceLock<Registry<Generation10>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Registry::<Generation10>::builder(OLDEST, CURRENT)
            .forward::<Generation7, Generation8>(7)
            .forward::<Generation8, Generation9>(8)
            .forward::<Generation9, Generation10>(9)
            .build()
            .unwrap_or_else(|e| panic!("the config generations do not chain: {e:?}"))
    })
}

/// Why a stamp is not a generation this build reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Unreadable {
    Newer,
    Older,
}

/// Whether this build reads `found`, as tidemark's registry judges it; a stamp
/// too large for a version is newer than any.
pub(super) fn readable(found: u64) -> Result<u32, Unreadable> {
    let Ok(version) = u32::try_from(found) else {
        return Err(Unreadable::Newer);
    };
    match registry().readable(version) {
        Ok(()) => Ok(version),
        Err(MigrateError::TooNew { .. }) => Err(Unreadable::Newer),
        Err(_) => Err(Unreadable::Older),
    }
}

/// The document as the generation `found` (one [`readable`] answered), typed
/// as that generation's object.
fn loaded(value: Value, found: u32) -> Box<dyn Any> {
    match found {
        7 => Box::new(Generation7(value)),
        8 => Box::new(Generation8(value)),
        9 => Box::new(Generation9(value)),
        _ => Box::new(Generation10(value)),
    }
}

/// `value`, written at generation `found`, carried up to [`CURRENT`].
pub(super) fn migrate(value: Value, found: u32) -> Value {
    match registry().migrate(loaded(value, found), found) {
        Ok(migrated) => migrated.object.0,
        Err(e) => unreachable!("the steps cannot fail and `found` was readable: {e:?}"),
    }
}

#[cfg(test)]
#[path = "generations.test.rs"]
mod tests;
