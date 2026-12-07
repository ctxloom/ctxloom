//! One config file as a layer, read through tidemark: the YAML form reads it
//! as a `tidemark_files::Value` (every key kept, scalars typed), the stamp
//! under `schema_version` says its generation, and the registry's steps carry
//! it up to the current one in memory. Nothing here writes.

use tidemark_files::{Loader, Value};
use tidemark_yaml::Yaml;

use crate::config::generations::{self, Unreadable};
use crate::config::{CURRENT, OLDEST};
use crate::error::ConfigError;
use coded_diagnostic::Report;

/// A layer read and upcast.
#[derive(Clone, PartialEq, Debug)]
pub struct Layer {
    /// The document at the current generation, stamped with it.
    pub tree: Value,
    /// The generation the file was written at.
    pub found: u32,
}

/// Read a layer's text. A blank or comments-only file is no layer (`None`).
///
/// # Errors
/// [`ConfigError::Syntax`] and [`ConfigError::NotAMapping`] for text that is
/// no document; [`ConfigError::AuthAmbiguous`] for an old `auth: { env: [..] }`
/// that does not say which credential type it meant; the generation errors
/// (too new, too old, a stamp that is no integer) as tidemark's registry
/// judges them.
pub fn read(text: &str) -> Result<Option<Layer>, ConfigError> {
    let source = Yaml::default()
        .read(&mut text.as_bytes())
        .map_err(|cause| ConfigError::Syntax {
            cause: Report::of(&cause),
        })?;
    let tree = match source.tree() {
        Value::Null => return Ok(None),
        Value::Map(entries) if entries.is_empty() => return Ok(None),
        tree @ Value::Map(_) => tree.clone(),
        _ => return Err(ConfigError::NotAMapping),
    };
    let found = generation(&tree)?;
    let version = match generations::readable(found) {
        Ok(version) => version,
        Err(Unreadable::Newer) => {
            return Err(ConfigError::TooNew {
                found,
                current: u64::from(CURRENT),
            })
        }
        Err(Unreadable::Older) => {
            return Err(ConfigError::TooOld {
                found,
                oldest: u64::from(OLDEST),
            })
        }
    };
    if version < CURRENT {
        generations::refuse_ambiguous_auth(&tree)?;
    }
    Ok(Some(Layer {
        tree: generations::migrate(tree, version),
        found: version,
    }))
}

/// The generation a layer declares: none is 0.
fn generation(tree: &Value) -> Result<u64, ConfigError> {
    match tree.entry("schema_version") {
        None => Ok(0),
        Some(Value::Int(n)) => u64::try_from(*n).map_err(|_| bad_stamp(&n.to_string())),
        Some(Value::UInt(n)) => Ok(*n),
        Some(Value::Str(text)) => text.trim().parse().map_err(|_| bad_stamp(text)),
        Some(other) => Err(bad_stamp(other.kind())),
    }
}

fn bad_stamp(found: &str) -> ConfigError {
    ConfigError::BadStamp {
        found: found.to_string(),
    }
}

#[cfg(test)]
#[path = "read.test.rs"]
mod tests;
