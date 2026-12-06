//! The one seam between the config's two value types: the layers are read and
//! merged as `tidemark_files::Value` (typed scalars, ply's graph), and the
//! consumers of the merged document and the in-place writers still hold the
//! text-only `angzarr_yaml::Value`. A scalar becomes its text.

use angzarr_yaml::Value as Text;
use tidemark_files::Value;

/// `value` as the text-only tree: a null stays null, a scalar is its text.
pub fn to_angzarr(value: &Value) -> Text {
    match value {
        Value::Null => Text::Null,
        Value::Seq(items) => Text::Seq(items.iter().map(to_angzarr).collect()),
        Value::Map(entries) => Text::Map(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), to_angzarr(value)))
                .collect(),
        ),
        scalar => Text::Scalar(scalar.text().unwrap_or_default()),
    }
}

/// `value` as the typed tree, every scalar its text: what an in-memory edit of
/// a config section (text-only) is laid in the graph as.
pub fn from_angzarr(value: &Text) -> Value {
    match value {
        Text::Null => Value::Null,
        Text::Scalar(text) => Value::Str(text.clone()),
        Text::Seq(items) => Value::Seq(items.iter().map(from_angzarr).collect()),
        Text::Map(entries) => Value::Map(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), from_angzarr(value)))
                .collect(),
        ),
    }
}

#[cfg(test)]
#[path = "convert.test.rs"]
mod tests;
