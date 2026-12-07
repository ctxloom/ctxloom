//! A config write is a section merge with sorted keys, and never heals a
//! corrupt file (plan §10 S2; Go's `config_save.go` `saveLocked`).
//!
//! The section a command owns (`agents`, `companions`, `default_agent`)
//! is replaced whole with the keys of its mappings sorted; every other key,
//! comment and the order of the file stay exactly as the file has them. A text
//! that does not parse is refused, never rewritten: "I could not read what is
//! there" is not "there is nothing there".

use tidemark_files::{DocPath, Edit, FilesError, Loader, Source, Value, Writer};
use tidemark_yaml::Yaml;

use crate::ConfigError;

/// Keys by bytes, a selector's `use` first (`{ use: KEY, KEY: {..} }`).
fn by_key(a: &(String, Value), b: &(String, Value)) -> std::cmp::Ordering {
    (a.0 != "use", &a.0).cmp(&(b.0 != "use", &b.0))
}

/// `value` with the keys of every mapping in it sorted (by bytes, `use`
/// first); lists keep their order.
pub fn sorted(value: &Value) -> Value {
    match value {
        Value::Map(entries) => {
            let mut out: Vec<(String, Value)> = entries
                .iter()
                .map(|(key, inner)| (key.clone(), sorted(inner)))
                .collect();
            out.sort_by(by_key);
            Value::Map(out)
        }
        Value::Seq(items) => Value::Seq(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// The section `key` with its mappings sorted, except an agent's engine
/// permissions documents (`agents.<n>.engine.<e>.permissions`), which are the
/// engine's own and are kept exactly as written, their order included (owner
/// rulings 135, 137: a verbatim copy; an engine may read its rules in order,
/// as opencode's last matching rule wins).
pub fn sorted_section(key: &str, value: &Value) -> Value {
    if key != "agents" {
        return sorted(value);
    }
    let Value::Map(agents) = value else {
        return sorted(value);
    };
    let mut out: Vec<(String, Value)> = agents
        .iter()
        .map(|(name, binding)| (name.clone(), sorted_binding(binding)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(out)
}

/// An agent binding sorted, its engine blocks' `permissions` kept as written.
fn sorted_binding(binding: &Value) -> Value {
    let Value::Map(entries) = binding else {
        return sorted(binding);
    };
    let mut out: Vec<(String, Value)> = entries
        .iter()
        .map(|(key, inner)| {
            let inner = match (key.as_str(), inner) {
                ("engine", Value::Map(blocks)) => {
                    let mut blocks: Vec<(String, Value)> = blocks
                        .iter()
                        .map(|(engine, block)| match block {
                            Value::Map(_) => (engine.clone(), sorted_block(block)),
                            other => (engine.clone(), other.clone()),
                        })
                        .collect();
                    blocks.sort_by(by_key);
                    Value::Map(blocks)
                }
                _ => sorted(inner),
            };
            (key.clone(), inner)
        })
        .collect();
    out.sort_by(by_key);
    Value::Map(out)
}

/// One engine block sorted, its `permissions` kept as written.
fn sorted_block(block: &Value) -> Value {
    let Value::Map(entries) = block else {
        return sorted(block);
    };
    let mut out: Vec<(String, Value)> = entries
        .iter()
        .map(|(key, inner)| {
            let inner = if key == "permissions" {
                inner.clone()
            } else {
                sorted(inner)
            };
            (key.clone(), inner)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(out)
}

/// The text split after a leading document marker (`---`, the one marker the
/// reader takes in stride), so the marker stays as written.
pub(crate) fn after_marker(text: &str) -> (&str, &str) {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let meaningful = line.trim();
        if meaningful.is_empty() || meaningful.starts_with('#') {
            offset += line.len();
            continue;
        }
        if line.trim_end() == "---" {
            return text.split_at(offset + line.len());
        }
        break;
    }
    ("", text)
}

/// A config text as the editor holds it: the text and its tree (a mapping, or
/// none where the text holds no key), ready for edits.
struct Held {
    source: Source,
    root: Value,
}

/// `existing` read through tidemark's YAML form. Refused as [`set_section`] is.
fn read(existing: &str) -> Result<Held, ConfigError> {
    let source = Yaml::default()
        .read(&mut existing.as_bytes())
        .map_err(|cause| ConfigError::Syntax {
            cause: coded_diagnostic::Report::of(&cause),
        })?;
    let blank = existing
        .lines()
        .all(|line| matches!(line.trim_start().chars().next(), None | Some('#')));
    match source.tree() {
        _ if blank => Ok(Held {
            // a text that holds no key is edited as an empty mapping
            source: Source::new(existing.to_string(), Value::Map(Vec::new())),
            root: Value::Null,
        }),
        Value::Map(_) => Ok(Held {
            root: source.tree().clone(),
            source,
        }),
        _ => Err(ConfigError::NotAMapping),
    }
}

fn unwritable(error: &FilesError) -> ConfigError {
    ConfigError::Unwritable {
        detail: error.to_string(),
    }
}

/// `held`'s text with `edits` made, its comments and every line they do not
/// name as they were.
fn edited(held: &Held, edits: &[Edit]) -> Result<String, ConfigError> {
    let mut out = Vec::new();
    Yaml::default()
        .apply(&held.source, edits, &mut out)
        .map_err(|e| unwritable(&e))?;
    String::from_utf8(out).map_err(|e| ConfigError::Unwritable {
        detail: e.to_string(),
    })
}

fn at(key: &str) -> DocPath {
    DocPath::root().child_key(key)
}

/// The value of the top-level `key` of `existing`, if it is there. Refused as
/// [`set_section`] is.
pub fn section(existing: &str, key: &str) -> Result<Option<Value>, ConfigError> {
    Ok(read(existing)?.root.entry(key).cloned())
}

/// `existing` stamped with the generation this build writes where it holds no
/// key at all (a file that is not there, blank, or only comments); as it is
/// where it holds any. A config with no stamp is not read, so a first write
/// makes one that is.
pub fn stamped(existing: &str) -> Result<String, ConfigError> {
    if read(existing)?.root != Value::Null {
        return Ok(existing.to_string());
    }
    set_section(
        existing,
        "schema_version",
        &Value::Int(i64::from(crate::config::CURRENT)),
    )
}

/// `existing` brought to the generation this build writes: a file of an older
/// generation that has just been written, so that a write never leaves a
/// stamp that lies about what is under it. The whole file is migrated as a
/// read migrates it ([`crate::config::read::read`]), each top-level key that
/// differs replaced (so only those keys' own lines change; the comments
/// elsewhere stay) and the stamp set. A file of the current generation, one
/// no migration reaches (older than [`crate::config::OLDEST`], newer than
/// [`crate::config::CURRENT`], or unreadable) and one the migration leaves as
/// it is are returned as they are: this is the explicit write-back of a
/// migration, made only where a writer is already rewriting the file (owner,
/// 2026-11-27).
pub fn upgraded(existing: &str) -> Result<String, ConfigError> {
    let held = read(existing)?;
    let generation = held
        .root
        .entry("schema_version")
        .and_then(Value::text)
        .and_then(|text| text.trim().parse::<u32>().ok());
    let reachable =
        generation.is_some_and(|g| (crate::config::OLDEST..crate::config::CURRENT).contains(&g));
    if !reachable {
        return Ok(existing.to_string());
    }
    let Some(layer) = crate::config::read::read(existing)? else {
        return Ok(existing.to_string());
    };
    let Value::Map(entries) = &layer.tree else {
        return Ok(existing.to_string());
    };
    let mut text = existing.to_string();
    for (key, value) in entries {
        if key == "schema_version" {
            continue;
        }
        if held.root.entry(key) != Some(value) {
            text = set_section(&text, key, value)?;
        }
    }
    if let Value::Map(held) = &held.root {
        for (key, _) in held {
            if key != "schema_version" && layer.tree.entry(key).is_none() {
                text = remove_section(&text, key)?;
            }
        }
    }
    set_section(
        &text,
        "schema_version",
        &Value::Int(i64::from(crate::config::CURRENT)),
    )
}

/// `existing` with the top-level `key` set to `value` (its mappings sorted, as
/// [`sorted_section`] sorts them):
/// replaced in place where it is, appended where it is not. Only the entry's
/// own lines change, and none when the section already holds `value`. Refused
/// if `existing` does not parse, or its root is not a mapping.
pub fn set_section(existing: &str, key: &str, value: &Value) -> Result<String, ConfigError> {
    let value = sorted_section(key, value);
    let held = read(existing)?;
    let edit = match held.root.entry(key) {
        Some(old) if sorted_section(key, old) == value => return Ok(existing.to_string()),
        Some(_) => Edit::Set {
            path: at(key),
            value,
        },
        None => Edit::Insert {
            path: at(key),
            value,
        },
    };
    let mut text = edited(&held, &[edit])?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

/// `existing` without the top-level `key` (its comments above it stay, as
/// tidemark's YAML form leaves them); unchanged where it is not there. Refused as [`set_section`] is.
pub fn remove_section(existing: &str, key: &str) -> Result<String, ConfigError> {
    let held = read(existing)?;
    if held.root.entry(key).is_none() {
        return Ok(existing.to_string());
    }
    edited(&held, &[Edit::Remove { path: at(key) }])
}

/// A fresh document: `doc`'s mappings sorted all the way down, written in
/// block style.
pub fn render_sorted(doc: &Value) -> String {
    let Value::Map(entries) = sorted(doc) else {
        return String::new();
    };
    let held = Held {
        source: Source::new(String::new(), Value::Map(Vec::new())),
        root: Value::Null,
    };
    let edits: Vec<Edit> = entries
        .into_iter()
        .map(|(key, value)| Edit::Insert {
            path: at(&key),
            value,
        })
        .collect();
    edited(&held, &edits).unwrap_or_default()
}

#[cfg(test)]
#[path = "section.test.rs"]
mod tests;
