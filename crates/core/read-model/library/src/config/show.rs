//! What `config show`, `agent show` and `engine show` render: the evaluated
//! value with each leaf's layer. These functions are the data; the formatting
//! (YAML, JSON, columns) is the caller's.

use ply::{path, Graph, Path, Segment};
use tidemark_files::Value;

use crate::config::evaluated::{Evaluated, ENGINE};

/// One leaf of the evaluated configuration and the layer that said it.
#[derive(Clone, PartialEq, Debug)]
pub struct ShownLeaf {
    /// Relative to the node shown, as written (`env.ANTHROPIC_API_KEY`).
    pub path: String,
    /// The keys of the leaf's place in the whole configuration (the node
    /// shown, then `path`), for what the schema says of its type.
    pub keys: Vec<String>,
    /// How many of `keys` name the node shown.
    pub depth: usize,
    /// The leaf's value as text (a template stays its template; masking is
    /// the renderer's).
    pub value: String,
    /// The leaf as the document holds it: a scalar, a whole list, an empty
    /// mapping.
    pub document: Value,
    /// The layer that said it: `default`, `home`, `project`, `env`,
    /// `--config-set`.
    pub layer: String,
}

/// The leaves under `path` of the whole configuration (`config show
/// [path]`): `path` is typed text, read at run time. `graph` is the
/// evaluated configuration's, or what the layers say alone
/// ([`Evaluated::said_graph`], `--raw`).
///
/// # Errors
/// A path that is not a path.
pub fn config_leaves(graph: &Graph, path: Option<&str>) -> Result<Vec<ShownLeaf>, ply::PlyError> {
    let at = match path {
        Some(typed) => Path::parse(typed)?,
        None => Path::root(),
    };
    Ok(leaves_at(graph, &at))
}

/// The leaves of `agents.<agent>.#engine`: what `agent show` renders.
pub fn agent_leaves(config: &Evaluated, agent: &str) -> Vec<ShownLeaf> {
    leaves_at(config.graph(), &path!("agents.{agent}.#engine"))
}

/// The leaves of `engines.<engine>`: what `engine show` renders for the
/// engine itself.
pub fn engine_leaves(config: &Evaluated, engine: &str) -> Vec<ShownLeaf> {
    leaves_at(config.graph(), &path!("engines.{engine}"))
}

fn keys_of(path: &Path) -> Vec<String> {
    path.segments()
        .iter()
        .map(|segment| match segment {
            Segment::Key(key) | Segment::Virtual(key) => key.clone(),
            Segment::Index(index) => index.to_string(),
            Segment::Wildcard => "*".to_string(),
        })
        .collect()
}

fn leaves_at(graph: &Graph, at: &Path) -> Vec<ShownLeaf> {
    let shown = keys_of(at);
    graph.get(at).map_or_else(Vec::new, |node| {
        node.leaves()
            .into_iter()
            .map(|leaf| ShownLeaf {
                path: leaf.path.to_string(),
                keys: shown.iter().cloned().chain(keys_of(&leaf.path)).collect(),
                depth: shown.len(),
                value: shown_text(leaf.value),
                document: leaf.value.clone(),
                layer: graph.layer_name(leaf.origin).to_string(),
            })
            .collect()
    })
}

/// A leaf's value as text: a scalar as it is, a list in flow form, an empty
/// mapping as `{}`.
fn shown_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Seq(items) => format!(
            "[{}]",
            items.iter().map(shown_text).collect::<Vec<_>>().join(", ")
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
