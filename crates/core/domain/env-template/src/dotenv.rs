//! The project's `.env` as a template source: the dotenv common subset,
//! parsed here and nowhere else (owner rulings 2026-11-27, task
//! threefold-canyon). `NAME=value`, an optional `export `, `#` comment lines,
//! a value bare, `'single'` (literal) or `"double"` (the escapes `\n \" \\`
//! only). No interpolation, no command substitution, no multiline. A line that
//! is malformed is skipped and counted by its number, never shown.

use std::collections::BTreeMap;

use crate::is_variable_name;

/// The largest `.env` read: a file over it is not read.
pub const MAX_BYTES: usize = 64 * 1024;

/// A parsed `.env`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Each name and its value; a later line of a name replaces an earlier.
    pub entries: BTreeMap<String, String>,
    /// The 1-based numbers of the lines that were skipped, malformed.
    pub skipped: Vec<usize>,
}

impl std::fmt::Debug for Parsed {
    /// The names alone: a value is a credential as often as not.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parsed")
            .field("names", &self.entries.keys().collect::<Vec<_>>())
            .field("skipped", &self.skipped)
            .finish()
    }
}

/// Parse `text`.
pub fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        match line.split_once('=').and_then(|(name, value)| {
            let name = name.trim();
            is_variable_name(name).then(|| value_of(value.trim()).map(|v| (name, v)))?
        }) {
            Some((name, value)) => {
                parsed.entries.insert(name.to_string(), value);
            }
            None => parsed.skipped.push(index + 1),
        }
    }
    parsed
}

/// A value: bare (up to a ` #` comment), single-quoted or double-quoted.
fn value_of(raw: &str) -> Option<String> {
    if let Some(rest) = raw.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return after_quote(&rest[end + 1..]).then(|| rest[..end].to_string());
    }
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return after_quote(&rest[at + 1..]).then_some(out),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                },
                other => out.push(other),
            }
        }
        return None;
    }
    let bare = raw.split(" #").next().unwrap_or(raw).trim_end();
    Some(bare.to_string())
}

/// What may follow a closing quote: nothing, or a comment.
fn after_quote(rest: &str) -> bool {
    let rest = rest.trim();
    rest.is_empty() || rest.starts_with('#')
}

#[cfg(test)]
#[path = "dotenv.test.rs"]
mod tests;
