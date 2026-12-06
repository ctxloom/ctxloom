//! The small edits the generation steps and the trust filters make to a
//! `tidemark_files::Value` mapping: the value type has readers only. Every
//! function leaves a value that is no mapping alone.

use tidemark_files::Value;

/// The entry `key` of a mapping, to change.
pub(crate) fn entry_mut<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Map(entries) => entries.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// `key` set to `new` in a mapping: replaced where it is, appended where it
/// is not.
pub(crate) fn set(value: &mut Value, key: &str, new: Value) {
    let Value::Map(entries) = value else { return };
    match entries.iter_mut().find(|(k, _)| k == key) {
        Some((_, existing)) => *existing = new,
        None => entries.push((key.to_string(), new)),
    }
}

/// `key` taken out of a mapping, and what it held.
pub(crate) fn remove(value: &mut Value, key: &str) -> Option<Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    let at = entries.iter().position(|(k, _)| k == key)?;
    Some(entries.remove(at).1)
}

/// The mapping of the pairs.
pub(crate) fn map<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Map(
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

/// A string value.
pub(crate) fn text(word: &str) -> Value {
    Value::Str(word.to_string())
}

/// Whether a mapping has no entry (a value that is no mapping has none).
pub(crate) fn is_empty_map(value: &Value) -> bool {
    matches!(value, Value::Map(entries) if entries.is_empty())
}

#[cfg(test)]
#[path = "value_ops.test.rs"]
mod tests;
