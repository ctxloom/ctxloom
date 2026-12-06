//! The layered configuration (Go's `internal/adapters/configload`,
//! `internal/shared/confload` and `internal/core/config`), as pure values:
//! the adapter reads the files and the process hands the environment and the
//! flags in.
//!
//! Precedence, lowest first: ctxloom's defaults, the home's `config.yaml`, the
//! project's, `CTXLOOM_CONFIG__<A>__<B>` variables, `--config-set path=value`
//! (ply's intake builds the layers; its graph merges them per key at every depth). Every file is
//! a mapping stamped `schema_version` (this build reads [`OLDEST`] to
//! [`CURRENT`]; an older generation is migrated in memory by tidemark's
//! registry, `generations`, nothing is written back). A value keeps its type
//! (`tidemark_files::Value`); the [`schema`] says what each key holds.

pub(crate) mod convert;
pub mod declared;
pub mod engines;
pub mod evaluated;
#[cfg(test)]
pub(crate) mod fixture;
mod generations;
pub mod intake;
pub mod isolation;
pub mod read;
pub mod schema;
pub mod show;
pub mod typed;
pub(crate) mod value_ops;

/// The generation this build reads and writes.
///
/// Generation 9 registers a companion by its name alone, with its state
/// (`companions: {name: {state: enabled|disabled}}`, OD-9, OD-10); the
/// bare-name list of generation 8 (the only one Go reads) is migrated in
/// memory, each name enabled. Generation 10 makes an `env` of an engine block
/// or an agent a mapping of templates (`VARIABLE: "${env:NAME}"`); the name
/// list of generation 9 is migrated in memory, each name a pass-through.
/// Generation 11 writes every setting with variants as `{ use: KEY, KEY: {..} }`:
/// an agent's `engine` (its per-engine blocks move under it), an engine's `auth`,
/// a `runtime`, and the image `base` (which moves from `isolation` into the
/// container variants of `runtime`); the older words are migrated in memory.
pub const CURRENT: u32 = 11;

/// The oldest generation it migrates.
pub const OLDEST: u32 = 7;
