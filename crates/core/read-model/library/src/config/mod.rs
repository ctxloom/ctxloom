//! The layered configuration (Go's `internal/adapters/configload`,
//! `internal/shared/confload` and `internal/core/config`), as pure values:
//! the adapter reads the files and the process hands the environment and the
//! flags in.
//!
//! Precedence, lowest first: the home's `config.yaml`, the project's,
//! `CTXLOOM_CONFIG_<PATH>` variables, `--config-set path=value`. Every file is
//! a mapping stamped `schema_version` (this build reads [`OLDEST`] to
//! [`CURRENT`]; an older generation is migrated in memory by tidemark's
//! registry, `generations`, nothing is written back). Every value is its text: the reader keeps no types, and the
//! [`schema`] says what each key holds.

pub mod declared;
pub mod engines;
pub mod evaluated;
#[cfg(test)]
mod fixture;
mod generations;
pub mod isolation;
pub mod layer;
pub mod overrides;
pub mod read;
pub mod schema;
pub mod show;
pub mod typed;

/// The generation this build reads and writes.
///
/// Generation 9 registers a companion by its name alone, with its state
/// (`companions: {name: {state: enabled|disabled}}`, OD-9, OD-10); the
/// bare-name list of generation 8 (the only one Go reads) is migrated in
/// memory, each name enabled. Generation 10 makes an `env` of an engine block
/// or an agent a mapping of templates (`VARIABLE: "${env:NAME}"`); the name
/// list of generation 9 is migrated in memory, each name a pass-through.
pub const CURRENT: u32 = 10;

/// The oldest generation it migrates.
pub const OLDEST: u32 = 7;

use angzarr_yaml::Value;

/// `layer` laid over `into`: mappings merge key by key, anything else the
/// layer has replaces (a list replaces a list; koanf's default).
pub(crate) fn deep_merge(into: &mut Value, layer: &Value) {
    match (into, layer) {
        (Value::Map(mine), Value::Map(theirs)) => {
            for (key, value) in theirs {
                match mine.iter_mut().find(|(k, _)| k == key) {
                    Some((_, existing)) => deep_merge(existing, value),
                    None => mine.push((key.clone(), value.clone())),
                }
            }
        }
        (me, other) => *me = other.clone(),
    }
}
