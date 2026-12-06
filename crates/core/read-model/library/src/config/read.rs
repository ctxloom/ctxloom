//! One config file as a layer, read through tidemark: the YAML form reads it
//! as a `tidemark_files::Value` (every key kept, scalars typed), the stamp
//! under `schema_version` says its generation, and the registry's steps carry
//! it up to the current one in memory. Nothing here writes.

use tidemark_files::Value;

use crate::error::ConfigError;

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
    let _ = text;
    todo!("read a layer through tidemark-yaml and the generation steps")
}

#[cfg(test)]
#[path = "read.test.rs"]
mod tests;
