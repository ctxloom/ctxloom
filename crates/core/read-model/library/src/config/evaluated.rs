//! The evaluated configuration: the layers (ctxloom's defaults, home, project,
//! the environment's overrides, `--config-set`) as one ply graph, merged per
//! key at every depth, each leaf knowing its layer; with the two overlays
//! ctxloom registers: `#engine` (an agent laid over the engine block its
//! `engine.use` names) and `#env` (the engine's env, then the selected auth
//! type's, composed per key).
//!
//! The defaults are a real layer, the bottom one ([`LAYER_DEFAULT`], built by
//! [`crate::config::defaults`] from what the layers above say and what the
//! adapters declare). A second graph holds the layers WITHOUT it: what the
//! files, the environment and the flags say, which a listing of bindings and a
//! `--raw` read ask for.

use std::sync::Arc;

use ply::{path, Graph, GraphBuilder, Overlay, Path, PlyError, Sourced};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use tidemark_files::Value;

use ply::intake::{env_layer, overrides_layer, EnvRules};
use process_env::EnvSnapshot;

use crate::config::declared::{check_variants, Declared};
use crate::config::defaults;
use crate::config::intake::{BySchema, ENV_PREFIX};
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
/// The environment's `CTXLOOM_CONFIG__<A>__<B>` layer, built by ply's intake.
pub const LAYER_ENV: &str = "env";
/// The layer a run's `--engine` is: one key, `agents.<agent>.engine.use`.
pub const LAYER_ENGINE: &str = "--engine";
/// The layer the probe agent is bound to the engine by, to read an engine's
/// own settings through an agent that says nothing else.
pub const LAYER_PROBE: &str = "(engine)";
/// The `--config-set path=value` layer, built by ply's intake.
pub const LAYER_FLAGS: &str = "--config-set";

/// One named layer, already upcast.
#[derive(Clone, PartialEq, Debug)]
pub struct NamedLayer {
    pub name: String,
    pub tree: Value,
}

/// The layers' builder, made afresh each time it is asked: told the default
/// layer to put at the bottom (none for the graph of what the layers say), a
/// graph is built from it, and again with one layer more for a run on another
/// engine.
type BuilderFn = dyn Fn(Option<Value>) -> GraphBuilder + Send + Sync;

/// The evaluated configuration.
#[derive(Clone)]
pub struct Evaluated {
    graph: Arc<Graph>,
    said: Arc<Graph>,
    layers: Arc<BuilderFn>,
    declared: Arc<Declared>,
}

impl std::fmt::Debug for Evaluated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Evaluated").finish_non_exhaustive()
    }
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

/// What a `Decode` says of a setting no layer holds.
pub const NOT_SET: &str = "no layer sets it";

/// The variables of an `env` mapping, in the order the layers hold them.
struct EnvEntries(Vec<(String, Sourced<String>)>);

impl<'de> Deserialize<'de> for EnvEntries {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<EnvEntries, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = EnvEntries;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a mapping of variable to template")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<EnvEntries, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, Sourced<String>>()? {
                    entries.push(entry);
                }
                Ok(EnvEntries(entries))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

/// `graph` with ctxloom's two overlays registered over every agent.
fn with_overlays(builder: GraphBuilder) -> Result<Graph, PlyError> {
    builder
        .overlay(ENGINE)
        .at(path!("agents.*"))
        .base_from_key(path!("engine.use"), path!("engines"))
        .overlay(ENV)
        .at(path!("agents.*"))
        .stack([
            path!("#engine.env"),
            path!("#engine.auth.#used.env"),
            path!("env"),
        ])
        .build()
}

impl Evaluated {
    /// The layers (lowest first) as one graph with `#engine` and `#env`
    /// registered for every agent, judged against what the adapters declare.
    ///
    /// # Errors
    /// [`ConfigError::UnknownVariant`] for a `use:` nobody declares.
    pub fn new(layers: Vec<NamedLayer>, declared: &Declared) -> Result<Evaluated, ConfigError> {
        Evaluated::over(named_layers(layers), declared)
    }

    /// The layers `builder` makes (ply's intake hands one back; `builder` is
    /// called again whenever the layers are needed afresh) with the overlays
    /// registered, judged as [`Evaluated::new`] judges.
    ///
    /// # Errors
    /// [`ConfigError::UnknownVariant`] for a `use:` nobody declares,
    /// [`ConfigError::Layers`] for a graph ply refuses.
    pub fn over(
        builder: impl Fn(Option<Value>) -> GraphBuilder + Send + Sync + 'static,
        declared: &Declared,
    ) -> Result<Evaluated, ConfigError> {
        let evaluated = Evaluated::assembled(Arc::new(builder), declared)?;
        check_variants(&evaluated.tree()?, declared)?;
        Ok(evaluated)
    }

    /// The graph of what the layers say, and the graph with the defaults they
    /// call for underneath.
    fn assembled(layers: Arc<BuilderFn>, declared: &Declared) -> Result<Evaluated, ConfigError> {
        let said = with_overlays(layers(None)).map_err(layers_refused)?;
        let said_tree = match said.get(&Path::root()) {
            Some(root) => root.decode::<Value>().map_err(layers_refused)?,
            None => Value::Map(Vec::new()),
        };
        let graph = with_overlays(layers(Some(defaults::of(&said_tree, declared))))
            .map_err(layers_refused)?;
        Ok(Evaluated {
            graph: Arc::new(graph),
            said: Arc::new(said),
            layers,
            declared: Arc::new(declared.clone()),
        })
    }

    /// As [`Evaluated::over`], without the judge of what the adapters declare:
    /// a `--degraded` read of a config that names an engine nobody declares.
    ///
    /// # Errors
    /// [`ConfigError::Layers`] for a graph ply refuses.
    pub fn unjudged(
        builder: impl Fn(Option<Value>) -> GraphBuilder + Send + Sync + 'static,
        declared: &Declared,
    ) -> Result<Evaluated, ConfigError> {
        Evaluated::assembled(Arc::new(builder), declared)
    }

    /// The configuration with `agent` bound to `engine`, one layer more on
    /// top, named `layer`, that says `agents.<agent>.engine.use`: a run on
    /// another engine (`run --engine`, [`LAYER_ENGINE`]), the probe agent that
    /// reads an engine's own settings ([`LAYER_PROBE`]).
    ///
    /// # Errors
    /// As [`Evaluated::over`].
    pub fn bound_to(
        &self,
        agent: &str,
        engine: &str,
        layer: &str,
    ) -> Result<Evaluated, ConfigError> {
        let tree = Value::Map(vec![(
            "agents".to_string(),
            Value::Map(vec![(
                agent.to_string(),
                Value::Map(vec![(
                    "engine".to_string(),
                    Value::Map(vec![("use".to_string(), Value::Str(engine.to_string()))]),
                )]),
            )]),
        )]);
        self.with_layer(layer, tree)
    }

    /// The configuration with one layer more on top, named `layer`: what a
    /// config would be were `tree` written over it.
    ///
    /// # Errors
    /// As [`Evaluated::over`].
    pub fn with_layer(&self, layer: &str, tree: Value) -> Result<Evaluated, ConfigError> {
        let layers = Arc::clone(&self.layers);
        let name = layer.to_string();
        Evaluated::over(
            move |defaults| layers(defaults).layer(name.clone(), tree.clone()),
            &self.declared,
        )
    }

    /// What the adapters declare.
    pub fn declared(&self) -> &Declared {
        &self.declared
    }

    /// The layers, defaults included, as one document, every key and its type
    /// kept.
    ///
    /// # Errors
    /// [`ConfigError::Layers`] for a graph that cannot be read whole.
    pub fn tree(&self) -> Result<Value, ConfigError> {
        match self.graph.get(&Path::root()) {
            Some(root) => root.decode::<Value>().map_err(layers_refused),
            None => Ok(Value::Map(Vec::new())),
        }
    }

    /// What the layers say, with no default under it: the merged document of
    /// the files, the environment and the flags.
    ///
    /// # Errors
    /// [`ConfigError::Layers`] for a graph that cannot be read whole.
    pub fn said_tree(&self) -> Result<Value, ConfigError> {
        match self.said.get(&Path::root()) {
            Some(root) => root.decode::<Value>().map_err(layers_refused),
            None => Ok(Value::Map(Vec::new())),
        }
    }

    /// The value at `at` among what the layers say (no default): a mapping
    /// whole, a list, a scalar; none where no layer holds it.
    pub fn said_at(&self, at: &Path) -> Option<Value> {
        self.said.get(at)?.decode::<Value>().ok()
    }

    /// The graph of what the layers say, with no default under it (a `--raw`
    /// show of the files alone reads it).
    pub fn said_graph(&self) -> &Graph {
        &self.said
    }

    /// The graph, for a consumer that reads `#` nodes (`graph.get(&path!(..))`).
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The name of the layer a value came from.
    pub fn layer_of<T>(&self, value: &Sourced<T>) -> &str {
        self.graph.layer_name(value.origin())
    }

    /// The composed environment of `agent` (`agents.<agent>.#env`): each
    /// variable's template text with the layer that said it.
    ///
    /// # Errors
    /// [`EvaluateError::AgentNotFound`] when no layer holds the agent.
    pub fn env(&self, agent: &str) -> Result<Vec<(String, Sourced<String>)>, EvaluateError> {
        self.require(agent)?;
        let at = path!("agents.{agent}.#env");
        match self.graph.get(&at) {
            Some(node) => node
                .decode::<EnvEntries>()
                .map(|entries| entries.0)
                .map_err(|e| decode_failed(&at, &e)),
            None => Ok(Vec::new()),
        }
    }

    /// `agent`'s settings: `agents.<agent>.#engine`, the selected auth type
    /// from `#engine.auth.#used`.
    ///
    /// # Errors
    /// [`EvaluateError::AgentNotFound`], [`EvaluateError::Decode`].
    pub fn effective(&self, agent: &str) -> Result<Effective, EvaluateError> {
        self.require(agent)?;
        Ok(Effective {
            engine: self.setting(&path!("agents.{agent}.engine.use"))?,
            auth: self.setting(&path!("agents.{agent}.#engine.auth.use"))?,
            runtime: self.optional(&path!("agents.{agent}.#engine.runtime.use"))?,
            model: self.optional(&path!("agents.{agent}.engine.#used.model"))?,
        })
    }

    /// The value at `at` (a mapping whole, a list, a scalar), every key and
    /// its type kept; none where no layer holds it.
    pub fn value_at(&self, at: &Path) -> Option<Value> {
        self.graph.get(at)?.decode::<Value>().ok()
    }

    /// The name of the highest layer that said any leaf under `at`.
    pub fn top_layer(&self, at: &Path) -> Option<String> {
        let node = self.graph.get(at)?;
        let origin = node.leaves().into_iter().map(|leaf| leaf.origin).max()?;
        Some(self.graph.layer_name(origin).to_string())
    }

    /// Whether some layer holds the agent `agent`.
    ///
    /// # Errors
    /// [`EvaluateError::AgentNotFound`] when none does.
    pub fn require(&self, agent: &str) -> Result<(), EvaluateError> {
        match self.graph.get(&path!("agents.{agent}")) {
            Some(_) => Ok(()),
            None => Err(EvaluateError::AgentNotFound {
                name: agent.to_string(),
            }),
        }
    }

    /// The text at `at`, with its layer: an error where no layer says it.
    pub fn setting(&self, at: &Path) -> Result<Sourced<String>, EvaluateError> {
        self.optional(at)?.ok_or_else(|| EvaluateError::Decode {
            path: at.to_string(),
            reason: NOT_SET.to_string(),
        })
    }

    /// The text at `at`, with its layer, where some layer says it.
    pub fn optional(&self, at: &Path) -> Result<Option<Sourced<String>>, EvaluateError> {
        match self.graph.get(at) {
            Some(node) => node
                .decode::<Sourced<String>>()
                .map(Some)
                .map_err(|e| decode_failed(at, &e)),
            None => Ok(None),
        }
    }
}

fn decode_failed(at: &Path, error: &PlyError) -> EvaluateError {
    EvaluateError::Decode {
        path: at.to_string(),
        reason: error.to_string(),
    }
}

fn layers_refused(error: PlyError) -> ConfigError {
    ConfigError::Layers {
        cause: coded_diagnostic::Report::of(&error),
    }
}

/// The files' texts (lowest first) as one evaluated configuration, for a
/// reader that has only the texts (doctor, the credential report): a layer that
/// does not read adds nothing (the loader refuses it where it matters), and a
/// `use:` nobody declares is the loader's to report, not judged here.
pub fn from_texts(texts: &[String], declared: &Declared) -> Evaluated {
    let layers: Vec<NamedLayer> = texts
        .iter()
        .enumerate()
        .filter_map(|(at, text)| {
            let layer = crate::config::read::read(text).ok().flatten()?;
            Some(NamedLayer {
                name: format!("layer-{at}"),
                tree: layer.tree,
            })
        })
        .collect();
    Evaluated::unjudged(named_layers(layers), declared).unwrap_or_else(|_| {
        // a graph ply refuses at registration cannot happen for these two overlays
        Evaluated::unjudged(named_layers(Vec::new()), declared).expect("an empty graph")
    })
}

/// `layers` as a builder: the default layer where there is one, then each
/// layer, lowest first.
fn named_layers(
    layers: Vec<NamedLayer>,
) -> impl Fn(Option<Value>) -> GraphBuilder + Send + Sync + 'static {
    move |defaults| {
        let bottom = match defaults {
            Some(tree) => Graph::builder().layer(LAYER_DEFAULT, tree),
            None => Graph::builder(),
        };
        layers.iter().fold(bottom, |builder, layer| {
            builder.layer(layer.name.clone(), layer.tree.clone())
        })
    }
}

/// The environment's and `--config-set`'s overrides as two named layers
/// (`env`, `--config-set`; one that sets nothing is not there), made by ply's
/// intake against `base`, the layers below, so a name typed in another case
/// finds its key. Only the layers: what intake refused is told by
/// [`crate::config::intake::Ingredients::intake`], which a load uses.
pub fn override_layers(
    base: &Value,
    environ: &[(String, String)],
    config_set: &[String],
) -> Vec<NamedLayer> {
    let env = EnvSnapshot::of(environ.iter().cloned());
    let rules = EnvRules {
        prefix: ENV_PREFIX,
        only: None,
        rename: None,
    };
    let from_env = env_layer(&env, &rules, base, &BySchema);
    let from_flags = overrides_layer(config_set, &BySchema);
    [(LAYER_ENV, from_env.value), (LAYER_FLAGS, from_flags.value)]
        .into_iter()
        .filter(|(_, tree)| matches!(tree, Value::Map(entries) if !entries.is_empty()))
        .map(|(name, tree)| NamedLayer {
            name: name.to_string(),
            tree,
        })
        .collect()
}

#[cfg(test)]
#[path = "evaluated.test.rs"]
mod tests;
