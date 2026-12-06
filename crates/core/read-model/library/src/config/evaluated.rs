//! The evaluated configuration: the layers (ctxloom's built-in defaults,
//! home, project, the environment's overrides, `--config-set`) as one ply
//! graph, merged per key at every depth, each leaf knowing its layer; with
//! the two overlays ctxloom registers: `#engine` (an agent laid over the
//! engine block its `engine.use` names) and `#env` (the engine's env, then the
//! selected auth type's, composed per key).

use ply::{Graph, Overlay, Sourced};
use serde::Deserialize;
use tidemark_files::Value;

use crate::config::declared::Declared;
use crate::error::ConfigError;

/// `agents.<a>.#engine`: the agent over its engine's block.
pub const ENGINE: Overlay = Overlay::new("engine");
/// `agents.<a>.#env`: the engine's env, then the selected auth type's env,
/// the agent's own entries winning per key.
pub const ENV: Overlay = Overlay::new("env");

/// The names of the layers, lowest first. A show prints these.
pub const LAYER_DEFAULT: &str = "default";
pub const LAYER_HOME: &str = "home";
pub const LAYER_PROJECT: &str = "project";
/// The environment's `CTXLOOM_CONFIG_<PATH>` layer, built by
/// `overrides` (the seam: its output as a `Value`).
pub const LAYER_ENV: &str = "env";
/// The `--config-set path=value` layer, built by `overrides`.
pub const LAYER_FLAGS: &str = "--config-set";

/// One named layer, already upcast.
#[derive(Clone, PartialEq, Debug)]
pub struct NamedLayer {
    pub name: String,
    pub tree: Value,
}

/// The evaluated configuration.
pub struct Evaluated {
    graph: Graph,
}

/// What an agent runs with, each setting with the layer that said it.
#[derive(Deserialize, Debug)]
pub struct Effective {
    pub engine: Sourced<String>,
    /// `engines.<e>.auth.use`, or the agent's own `auth.use`.
    pub auth: Sourced<String>,
    pub runtime: Option<Sourced<String>>,
    pub model: Option<Sourced<String>>,
}

/// Why an agent's settings cannot be evaluated.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EvaluateError {
    AgentNotFound { name: String },
    Config(ConfigError),
    Decode { path: String, reason: String },
}

impl Evaluated {
    /// The layers (lowest first) as one graph with `#engine` and `#env`
    /// registered for every agent, judged against what the adapters declare.
    ///
    /// # Errors
    /// [`ConfigError::UnknownVariant`] for a `use:` nobody declares.
    pub fn new(layers: Vec<NamedLayer>, declared: &Declared) -> Result<Evaluated, ConfigError> {
        let _ = (layers, declared);
        todo!("Evaluated::new")
    }

    /// The graph, for a consumer that reads `#` nodes (`graph.get(&path!(..))`).
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The name of the layer a value came from.
    pub fn layer_of<T>(&self, value: &Sourced<T>) -> &str {
        let _ = value;
        todo!("layer name of an origin")
    }

    /// The composed environment of `agent` (`agents.<agent>.#env`): each
    /// variable's template text with the layer that said it.
    ///
    /// # Errors
    /// [`EvaluateError::AgentNotFound`] when no layer holds the agent.
    pub fn env(&self, agent: &str) -> Result<Vec<(String, Sourced<String>)>, EvaluateError> {
        let _ = agent;
        todo!("agents.<a>.#env")
    }

    /// `agent`'s settings: `agents.<agent>.#engine`, the selected auth type
    /// from `#engine.auth.#used`.
    ///
    /// # Errors
    /// [`EvaluateError::AgentNotFound`], [`EvaluateError::Decode`].
    pub fn effective(&self, agent: &str) -> Result<Effective, EvaluateError> {
        let _ = agent;
        todo!("agents.<a>.#engine decoded")
    }
}

/// The environment's and `--config-set`'s overrides as two named layers
/// (`env`, `--config-set`), built by the existing `overrides` code against
/// `base`, the layers below, so a path typed in another case finds its key.
/// THE SEAM: everything about the intake (variable names, case, schema
/// resolution, coercion) stays in `overrides`; only its resolved mapping is
/// turned into a `Value` here, so a shared intake can replace this function.
/// The problems the intake names stay notices, as today.
pub fn override_layers(
    base: &Value,
    environ: &[(String, String)],
    config_set: &[String],
) -> Vec<NamedLayer> {
    let _ = (base, environ, config_set);
    todo!("overrides as named layers")
}

#[cfg(test)]
#[path = "evaluated.test.rs"]
mod tests;
