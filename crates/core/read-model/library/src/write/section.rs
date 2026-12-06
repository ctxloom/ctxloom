//! A config write is a section merge with sorted keys, and never heals a
//! corrupt file (plan §10 S2; Go's `config_save.go` `saveLocked`).
//!
//! The section a command owns (`agents`, `companions`, `default_agent`)
//! is replaced whole with the keys of its mappings sorted; every other key,
//! comment and the order of the file stay exactly as the file has them. A text
//! that does not parse is refused, never rewritten: "I could not read what is
//! there" is not "there is nothing there".

use angzarr_yaml::edit::{Document, EditError, EditProblem};
use angzarr_yaml::Value;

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

/// A fresh document: `doc`'s mappings sorted all the way down, written in
/// block style.
pub fn render_sorted(doc: &Value) -> String {
    angzarr_yaml::write(&sorted(doc), usize::MAX)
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

/// The text read as a document: the root's value, and the editable document of
/// the text past its marker.
fn read(existing: &str) -> Result<(String, Value, Document), ConfigError> {
    let (marker, rest) = after_marker(existing);
    let root = angzarr_yaml::parse(rest).map_err(|cause| syntax(&cause))?;
    if !matches!(root, Value::Null | Value::Map(_)) {
        return Err(ConfigError::NotAMapping);
    }
    let doc = Document::parse(rest).map_err(|cause| syntax(&cause))?;
    Ok((marker.to_string(), root, doc))
}

fn syntax(cause: &angzarr_yaml::Error) -> ConfigError {
    ConfigError::Syntax {
        cause: coded_diagnostic::Report::of(cause),
    }
}

fn unwritable(error: &EditError) -> ConfigError {
    match error.problem {
        EditProblem::NotAMapping => ConfigError::NotAMapping,
        _ => ConfigError::Unwritable {
            detail: format!("{:?}", error.problem),
        },
    }
}

/// The value of the top-level `key` of `existing`, if it is there. Refused as
/// [`set_section`] is.
pub fn section(existing: &str, key: &str) -> Result<Option<Value>, ConfigError> {
    let (_, root, _) = read(existing)?;
    Ok(root.get(key).cloned())
}

/// `existing` stamped with the generation this build writes where it holds no
/// key at all (a file that is not there, blank, or only comments); as it is
/// where it holds any. A config with no stamp is not read, so a first write
/// makes one that is.
pub fn stamped(existing: &str) -> Result<String, ConfigError> {
    let (_, root, _) = read(existing)?;
    if root != Value::Null {
        return Ok(existing.to_string());
    }
    set_section(
        existing,
        "schema_version",
        &Value::Scalar(crate::config::CURRENT.to_string()),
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
    let (_, root, _) = read(existing)?;
    let generation = match root.get("schema_version") {
        Some(Value::Scalar(text)) => text.trim().parse::<u32>().ok(),
        _ => None,
    };
    let reachable =
        generation.is_some_and(|g| (crate::config::OLDEST..crate::config::CURRENT).contains(&g));
    if !reachable {
        return Ok(existing.to_string());
    }
    let Some(layer) = crate::config::read::read(existing)? else {
        return Ok(existing.to_string());
    };
    let migrated = crate::config::convert::to_angzarr(&layer.tree);
    let Value::Map(entries) = &migrated else {
        return Ok(existing.to_string());
    };
    let mut text = existing.to_string();
    for (key, value) in entries {
        if key == "schema_version" {
            continue;
        }
        if root.get(key) != Some(value) {
            text = set_section(&text, key, value)?;
        }
    }
    if let Value::Map(held) = &root {
        for (key, _) in held {
            if key != "schema_version" && migrated.get(key).is_none() {
                text = remove_section(&text, key)?;
            }
        }
    }
    set_section(
        &text,
        "schema_version",
        &Value::Scalar(crate::config::CURRENT.to_string()),
    )
}

/// `existing` with the top-level `key` set to `value` (its mappings sorted, as
/// [`sorted_section`] sorts them):
/// replaced in place where it is, appended where it is not. Only the entry's
/// own lines change, and none when the section already holds `value`. Refused
/// if `existing` does not parse, or its root is not a mapping.
pub fn set_section(existing: &str, key: &str, value: &Value) -> Result<String, ConfigError> {
    let value = sorted_section(key, value);
    let (marker, root, mut doc) = read(existing)?;
    if root == Value::Null {
        let mut text = existing.to_string();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&angzarr_yaml::write(
            &Value::Map(vec![(key.to_string(), value)]),
            usize::MAX,
        ));
        return Ok(text);
    }
    if root.get(key).map(|held| sorted_section(key, held)).as_ref() == Some(&value) {
        return Ok(existing.to_string());
    }
    doc.set(&[], key, &value, usize::MAX)
        .map_err(|e| unwritable(&e))?;
    let mut text = format!("{marker}{}", doc.text());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

/// `existing` without the top-level `key` (and the comments directly above
/// it); unchanged where it is not there. Refused as [`set_section`] is.
pub fn remove_section(existing: &str, key: &str) -> Result<String, ConfigError> {
    let (marker, root, mut doc) = read(existing)?;
    if root.get(key).is_none() {
        return Ok(existing.to_string());
    }
    doc.remove_key(&[], key).map_err(|e| unwritable(&e))?;
    Ok(format!("{marker}{}", doc.text()))
}

#[cfg(test)]
#[path = "section.test.rs"]
mod tests;
