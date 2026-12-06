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

#[cfg(test)]
#[path = "convert.test.rs"]
mod tests;
