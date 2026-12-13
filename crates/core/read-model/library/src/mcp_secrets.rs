//! An MCP server's secrets, split from its file (D-secrets). The committed
//! file `mcp/<server>.yaml` keeps a reference where a header's or an
//! environment variable's value was, `${secret:<map>.<name>}`
//! (`${secret:headers.Authorization}`); the values are the library's secrets
//! overlay, `secrets/<bundle>/<server>.yaml`, mode 0600 and untracked.
//!
//! Pure: text in, text out. The overlay's reading, writing and mode are the
//! caller's, and so is where a resolved value goes (a launch, never a file).
//!
//! The old shape (every library wrote its values inline) is version 0 of a
//! server's file; the split is the step to version 1, a tidemark registry
//! like every stored shape that changed, and a file already at version 1
//! splits to itself.

use std::collections::BTreeMap;

use angzarr_yaml::Value;
use tidemark::Registry;

/// What opens a reference in a server's file.
pub const REFERENCE: &str = "${secret:";

/// The maps of a server's file whose values are secrets.
const SECRET_MAPS: [&str; 2] = ["env", "headers"];

/// A server's file as every library wrote it before the split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpFileV0(pub String);

/// A server's file as the split leaves it: the references' file and the
/// values they name, by `<map>.<name>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpFileV1 {
    pub file: String,
    pub overlay: BTreeMap<String, String>,
}

/// 0 to 1: each value of `env` and `headers` that is not a reference becomes
/// one, and its value the overlay's. A file with none to take out, or that
/// does not parse, is carried as it is.
impl From<McpFileV0> for McpFileV1 {
    fn from(old: McpFileV0) -> McpFileV1 {
        let unchanged = |text: String| McpFileV1 {
            file: text,
            overlay: BTreeMap::new(),
        };
        let Ok(Value::Map(entries)) = angzarr_yaml::parse(&old.0) else {
            return unchanged(old.0);
        };
        let mut overlay = BTreeMap::new();
        let mut out = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            let value = match (SECRET_MAPS.contains(&key.as_str()), value) {
                (true, Value::Map(inner)) => Value::Map(
                    inner
                        .into_iter()
                        .map(|(name, value)| match value {
                            Value::Scalar(plain) if !plain.starts_with(REFERENCE) => {
                                let at = format!("{key}.{name}");
                                overlay.insert(at.clone(), plain);
                                (name, Value::Scalar(format!("{REFERENCE}{at}}}")))
                            }
                            other => (name, other),
                        })
                        .collect(),
                ),
                (_, other) => other,
            };
            out.push((key, value));
        }
        if overlay.is_empty() {
            return unchanged(old.0);
        }
        McpFileV1 {
            file: angzarr_yaml::write(&Value::Map(out), usize::MAX),
            overlay,
        }
    }
}

/// A server's file versions: version 0 is the unstamped inline shape.
pub(crate) fn registry() -> Registry<McpFileV1> {
    Registry::builder(tidemark::UNSTAMPED, 1)
        .forward::<McpFileV0, McpFileV1>(tidemark::UNSTAMPED)
        .build()
        .unwrap_or_else(|e| panic!("the MCP file versions do not chain: {e}"))
}

/// `text`, a server's file of any version, as version 1: its references and
/// the overlay its inline values (if it had any) make.
pub fn current(text: &str) -> McpFileV1 {
    registry()
        .migrate_from(McpFileV0(text.to_string()), tidemark::UNSTAMPED)
        .map_or_else(
            |_| McpFileV1 {
                file: text.to_string(),
                overlay: BTreeMap::new(),
            },
            |migrated| migrated.object,
        )
}

/// The fields of a server's file that hold a value a secret could be in and
/// that a launch does not seal: `url` and `args`, as the file has them set.
pub fn unsealed_fields(file: &str) -> Vec<&'static str> {
    let Ok(Value::Map(entries)) = angzarr_yaml::parse(file) else {
        return Vec::new();
    };
    ["url", "args"]
        .into_iter()
        .filter(|name| {
            entries.iter().any(|(key, value)| {
                key == name
                    && match value {
                        Value::Scalar(text) => !text.is_empty(),
                        Value::Seq(items) => !items.is_empty(),
                        _ => false,
                    }
            })
        })
        .collect()
}

/// A server's file as a write leaves it, from `text` (its file, with values or references as the
/// writer gave them) and `held` (the overlay it had): the file keeps references, and the overlay
/// is `held` under the values `text` carried, with only the entries the file still names.
pub fn split_for_write(
    text: &str,
    held: &BTreeMap<String, String>,
) -> (String, BTreeMap<String, String>) {
    let read = current(text);
    let mut overlay = held.clone();
    overlay.extend(read.overlay);
    overlay.retain(|name, _| read.file.contains(&format!("{REFERENCE}{name}}}")));
    (read.file, overlay)
}

/// `file` with each reference replaced by its value in `overlay`: what a
/// launch is given, never written. A reference with no value is left as
/// written, so a missing secret is seen and not silently empty.
pub fn resolve(file: &str, overlay: &BTreeMap<String, String>) -> String {
    let Ok(Value::Map(entries)) = angzarr_yaml::parse(file) else {
        return file.to_string();
    };
    let named = |plain: &str| {
        plain
            .strip_prefix(REFERENCE)
            .and_then(|rest| rest.strip_suffix('}'))
            .and_then(|name| overlay.get(name))
            .cloned()
    };
    let mut changed = false;
    let entries: Vec<(String, Value)> = entries
        .into_iter()
        .map(
            |(key, value)| match (SECRET_MAPS.contains(&key.as_str()), value) {
                (true, Value::Map(inner)) => {
                    let inner = inner
                        .into_iter()
                        .map(|(name, value)| match value {
                            Value::Scalar(plain) => match named(&plain) {
                                Some(secret) => {
                                    changed = true;
                                    (name, Value::Scalar(secret))
                                }
                                None => (name, Value::Scalar(plain)),
                            },
                            other => (name, other),
                        })
                        .collect();
                    (key, Value::Map(inner))
                }
                (_, other) => (key, other),
            },
        )
        .collect();
    if !changed {
        return file.to_string();
    }
    angzarr_yaml::write(&Value::Map(entries), usize::MAX)
}

/// `value`, a header's or an environment variable's, as its overlay value
/// when it is a reference the overlay (names as `parse_overlay` gives them)
/// holds; as written otherwise, a reference with no value included.
pub fn resolve_value(value: &str, overlay: &BTreeMap<String, String>) -> String {
    value
        .strip_prefix(REFERENCE)
        .and_then(|rest| rest.strip_suffix('}'))
        .and_then(|name| overlay.get(name))
        .cloned()
        .unwrap_or_else(|| value.to_string())
}

/// The overlay file's text: its two maps, `env` and `headers`.
pub fn overlay_text(overlay: &BTreeMap<String, String>) -> String {
    let mut maps: BTreeMap<&str, Vec<(String, Value)>> = BTreeMap::new();
    for (at, value) in overlay {
        if let Some((map, name)) = at.split_once('.') {
            maps.entry(map)
                .or_default()
                .push((name.to_string(), Value::Scalar(value.clone())));
        }
    }
    let document = maps
        .into_iter()
        .map(|(map, entries)| (map.to_string(), Value::Map(entries)))
        .collect();
    angzarr_yaml::write(&Value::Map(document), usize::MAX)
}

/// The names and values an overlay file holds; none for a file that does not
/// read.
pub fn parse_overlay(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Ok(Value::Map(maps)) = angzarr_yaml::parse(text) {
        for (map, inner) in maps {
            if let Value::Map(entries) = inner {
                for (name, value) in entries {
                    if let Value::Scalar(value) = value {
                        out.insert(format!("{map}.{name}"), value);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "mcp_secrets.test.rs"]
mod tests;
