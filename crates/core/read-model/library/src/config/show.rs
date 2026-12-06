//! What `config show`, `agent show` and `engine show` render: the evaluated
//! value with each leaf's layer. These functions are the data; the formatting
//! (YAML, JSON, columns) is the caller's.

use ply::Path;

use crate::config::evaluated::Evaluated;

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
    let _ = (config, path);
    todo!("config show leaves")
}

/// The leaves of `agents.<agent>.#engine`: what `agent show` renders.
pub fn agent_leaves(config: &Evaluated, agent: &str) -> Vec<ShownLeaf> {
    let _ = (config, agent);
    todo!("agent show leaves")
}

/// The leaves of `engines.<engine>`: what `engine show` renders for the
/// engine itself.
pub fn engine_leaves(config: &Evaluated, engine: &str) -> Vec<ShownLeaf> {
    let _ = (config, engine);
    todo!("engine show leaves")
}

/// The path a leaf is read at (kept so a caller can chain `NodeRef::get`).
pub fn at(path: &str) -> Result<Path, ply::PlyError> {
    Path::parse(path)
}

#[cfg(test)]
#[path = "show.test.rs"]
mod tests;
