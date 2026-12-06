//! What `config show`, `agent show` and `engine show` render: the evaluated
//! value with each leaf's layer. These functions are the data; the formatting
//! (YAML, JSON, columns) is the caller's.

use ply::{path, Path};
use tidemark_files::Value;

use crate::config::evaluated::{Evaluated, ENGINE};

/// One leaf of the evaluated configuration and the layer that said it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShownLeaf {
    /// Relative to the node shown, as written (`env.ANTHROPIC_API_KEY`).
    pub path: String,
    /// The leaf's value as text (a template stays its template; masking is
    /// the renderer's).
    pub value: String,
    /// The layer that said it: `default`, `home`, `project`, `env`,
    /// `--config-set`.
    pub layer: String,
}

/// The leaves under `path` of the whole configuration (`config show
/// [path]`): `path` is typed text, read at run time.
///
/// # Errors
/// A path that is not a path.
pub fn config_leaves(
    config: &Evaluated,
    path: Option<&str>,
) -> Result<Vec<ShownLeaf>, ply::PlyError> {
    let at = match path {
        Some(typed) => Path::parse(typed)?,
        None => Path::root(),
    };
    Ok(leaves_at(config, &at))
}

/// The leaves of `agents.<agent>.#engine`: what `agent show` renders.
pub fn agent_leaves(config: &Evaluated, agent: &str) -> Vec<ShownLeaf> {
    leaves_at(config, &path!("agents.{agent}.#engine"))
}

/// The leaves of `engines.<engine>`: what `engine show` renders for the
/// engine itself.
pub fn engine_leaves(config: &Evaluated, engine: &str) -> Vec<ShownLeaf> {
    leaves_at(config, &path!("engines.{engine}"))
}

fn leaves_at(config: &Evaluated, at: &Path) -> Vec<ShownLeaf> {
    let graph = config.graph();
    graph.get(at).map_or_else(Vec::new, |node| {
        node.leaves()
            .into_iter()
            .map(|leaf| ShownLeaf {
                path: leaf.path.to_string(),
                value: shown(leaf.value),
                layer: graph.layer_name(leaf.origin).to_string(),
            })
            .collect()
    })
}

/// A leaf's value as text: a scalar as it is, a list in flow form, an empty
/// mapping as `{}`.
fn shown(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Seq(items) => format!(
            "[{}]",
            items.iter().map(shown).collect::<Vec<_>>().join(", ")
        ),
        Value::Map(_) => "{}".to_string(),
        scalar => scalar.text().unwrap_or_default(),
    }
}

/// The path a leaf is read at (kept so a caller can chain `NodeRef::get`).
pub fn at(path: &str) -> Result<Path, ply::PlyError> {
    Path::parse(path)
}

#[cfg(test)]
#[path = "show.test.rs"]
mod tests;
