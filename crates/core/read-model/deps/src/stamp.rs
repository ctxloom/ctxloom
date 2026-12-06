//! A YAML document's version, as tidemark judges it: the stamp is read by
//! tidemark's YAML form (the root key `schema_version`; no stamp is version
//! 0), the registry says whether this build reads it, and carries it up to
//! the current generation in memory. Nothing here writes.
//!
//! A version this build does not read keeps its own codes
//! (`deps-too-new`, `deps-too-old`, which a client may match); a stamp that
//! is no version, a root that is no mapping and a step that fails are
//! `deps-unreadable`, tidemark's typed error as the cause.

use std::any::Any;

use angzarr_yaml::Value;
use coded_diagnostic::Report;
use tidemark::{MigrateError, Obj, Registry, Version};
use tidemark_files::{FilesError, Layout};
use tidemark_yaml::Yaml;

use crate::DepsError;

/// The root key the version is kept under.
pub(crate) const STAMP_KEY: &str = "schema_version";

/// The version `text` is stamped with.
pub(crate) fn detect(text: &str) -> Result<Version, FilesError> {
    Layout::new(Yaml::default())
        .root_key(STAMP_KEY)
        .detect(&mut text.as_bytes())
}

/// `error` as this crate says it, for the file `path` of `kind`.
pub(crate) fn refusal(error: MigrateError, path: &str, kind: &str) -> DepsError {
    match error {
        MigrateError::TooNew { found, current } => DepsError::TooNew {
            path: path.to_string(),
            kind: kind.to_string(),
            found: u64::from(found),
            current: u64::from(current),
        },
        MigrateError::TooOld { found, oldest } => DepsError::TooOld {
            path: path.to_string(),
            kind: kind.to_string(),
            found: u64::from(found),
            oldest: u64::from(oldest),
        },
        other => DepsError::Unreadable {
            path: path.to_string(),
            cause: Report::of(&other),
        },
    }
}

/// The version of `text` (the file `path` of `kind`), as this crate says a
/// refusal of it.
pub(crate) fn version_of(text: &str, path: &str, kind: &str) -> Result<Version, DepsError> {
    detect(text).map_err(|error| match error {
        FilesError::Migrate { cause, .. } => refusal(cause, path, kind),
        other => DepsError::Unreadable {
            path: path.to_string(),
            cause: Report::of(&other),
        },
    })
}

/// `parsed`, the document of `text` (the file `path` of `kind`), carried up
/// to the registry's current generation: `loaded` gives it as the type of
/// the version it was written at.
pub(crate) fn migrated<C: Any>(
    registry: &Registry<C>,
    text: &str,
    parsed: Value,
    loaded: fn(Value, Version) -> Obj,
    (path, kind): (&str, &str),
) -> Result<C, DepsError> {
    let found = version_of(text, path, kind)?;
    registry
        .migrate(loaded(parsed, found), found)
        .map(|migrated| migrated.object)
        .map_err(|e| refusal(e, path, kind))
}
