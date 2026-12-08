//! The engines block and an agent's effective settings, read from the
//! evaluated configuration ([`Evaluated`]: ply's graph, per key at every
//! depth, each leaf knowing its layer).
//!
//! An agent's settings are ONE merge, made by the graph: the engine block its
//! `engine.use` names, with the agent's own binding laid over it per key at
//! every depth (`agents.<a>.#engine`; owner ruling 2026-12-06: every engine
//! key is overridable by an agent), and the environment composed from the
//! engine's `env`, the selected credential type's and the agent's
//! (`agents.<a>.#env`). What this module adds is only what no merge says: the
//! isolation guard
//! ([`runtime_change`]), the credential SOURCE ([`AuthSource`]: where it
//! comes from, never a value) and the trust rule for a project layer
//! ([`strip_project_only`]). A value no layer says is the DEFAULT layer's
//! ([`super::defaults`]), a layer of the graph like the others. `model`,
//! `effort` and `permissions` are the agent's per-engine settings
//! (`agents.<a>.engine.<engine>`); `permissions` is the engine's own
//! document, passed to it verbatim (owner rulings 133-139), with ctxloom's
//! default document for claude when the agent writes none.

use std::cmp::Ordering;
use std::time::Duration;

use env_template::{Entry, Template};
use isolation_axes::Runtime;
use ply::{path, Origin, Path, Sourced as Said};
use tidemark_files::Value;

pub use super::declared::DEFAULT_ENGINE;
use super::defaults;
use super::evaluated::{
    EvaluateError, Evaluated, ENGINE, LAYER_DEFAULT, LAYER_ENGINE, LAYER_PROBE, NOT_SET,
};
use super::value_ops::{entry_mut, is_empty_map, remove};

/// How long an ask waits for an answer when its engine's block says no
/// `approval_timeout` (OD-41): 300 seconds.
pub const APPROVAL_TIMEOUT_DEFAULT: Duration = Duration::from_secs(300);

/// A value and the name of the layer that said it (`default`, `home`,
/// `project`, `env`, `--config-set`, or `--engine`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sourced<T> {
    pub value: T,
    pub layer: String,
}

impl<T> Sourced<T> {
    fn of(value: T, layer: &str) -> Sourced<T> {
        Sourced {
            value,
            layer: layer.to_string(),
        }
    }

    /// Whether nothing said it: ctxloom's built-in stands.
    pub fn is_default(&self) -> bool {
        self.layer == LAYER_DEFAULT
    }
}

/// How a runtime differs from the one another layer would have given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    /// A runtime replaced by one lower in isolation-axes' order (a container
    /// by the host, or rootless by rootful), or by a word the axes do not
    /// know: it cannot be shown to be no weaker.
    Weakens,
    /// A runtime replaced by one higher in that order.
    Strengthens,
}

/// The isolation guard: what moving from runtime `from` to runtime `to` is,
/// `None` when they are the same. Pure; the order is `isolation-axes`':
/// host < container-rootful < container-rootless. A word the axes do not know
/// cannot be ranked, so a change to or from one is `Weakens`: a typo over a
/// default is never silently restated.
pub fn runtime_change(from: &str, to: &str) -> Option<Change> {
    if from == to {
        return None;
    }
    let (Ok(from), Ok(to)) = (Runtime::of(from), Runtime::of(to)) else {
        return Some(Change::Weakens);
    };
    match from.rank().cmp(&to.rank()) {
        Ordering::Equal => None,
        Ordering::Greater => Some(Change::Weakens),
        Ordering::Less => Some(Change::Strengthens),
    }
}

/// Whether `name` is an environment variable name:
/// `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What the agent did to the runtime the lower layers would have given.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Override {
    /// The agent said nothing: the engine default (else the project key, else
    /// `host`) stands.
    Inherited,
    /// The agent said exactly what the lower layers say.
    Restated,
    /// The agent said something else. `replaced` is what would have stood
    /// (with the layer that said it); `change` is how the two differ. Shown
    /// loudly by `agent show` / `engine show`, never silent, never merged.
    Replaced {
        replaced: Sourced<String>,
        /// The key `replaced` was said at (`engines.<e>.runtime`, `runtime`).
        replaced_key: String,
        change: Change,
    },
}

/// Where an engine's credential comes from. A SOURCE, never a secret.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AuthSource {
    /// The engine needs no credential (`auth: { use: none }`).
    None,
    /// `auth: { use: login }`: the human's own login is shared in place;
    /// nothing is read from the environment.
    Login,
    /// Any one of the named variables, non-empty, authenticates; and/or a
    /// credentials file, which only the human's own primary session may share.
    Credential {
        env: Vec<String>,
        file: Option<String>,
    },
}

/// What `doctor --check credentials` / doctor find of a source.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AuthState {
    /// `auth: none`.
    NotNeeded,
    /// Present, and through which source (the variable's name or the file's
    /// path, never a value).
    Present { via: String },
    /// Nothing the run may use is there.
    Missing,
}

/// Every variable an engine's adapter accepts a credential in, whichever type
/// carries it: what a refusal or a remedy that is not about one type names
/// (claude-code takes `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY`;
/// opencode the keys of its Anthropic and OpenAI providers; the mocks need
/// none). A mirror of what the adapters declare, until they declare it.
pub fn accepted_variables(engine: &str) -> Vec<String> {
    let env: &[&str] = match engine {
        "claude-code" => &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
        "opencode" => &["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
        _ => &[],
    };
    env.iter().map(ToString::to_string).collect()
}

/// The variables a credential type of an engine is carried in, when its block
/// names none: a mirror of what the engine adapters declare, until the
/// adapters declare them (the design's corporate-shrink input), pinned by a
/// drift test.
pub fn builtin_variables(engine: &str, kind: &str) -> Vec<&'static str> {
    match (engine, kind) {
        ("claude-code", "subscription") => vec!["CLAUDE_CODE_OAUTH_TOKEN"],
        ("claude-code", "api-key") => vec!["ANTHROPIC_API_KEY"],
        ("opencode", "provider-keys") => vec!["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
        _ => Vec::new(),
    }
}

impl AuthSource {
    /// Whether a run is refused for lacking the credential the DEFAULT layer
    /// gives `engine`: opencode's keys are optional (a keyless run, on its free
    /// models, is allowed); every other source is required. Not user-visible.
    pub fn required(engine: &str) -> bool {
        engine != "opencode"
    }

    /// Whether the source is satisfied. `exported(name)` says a variable is
    /// set and non-empty; `file_present(path)` says the file exists. A CHILD
    /// agent is satisfied by `env` alone (never a shared file); the human's
    /// PRIMARY session also by `file`.
    pub fn status(
        &self,
        for_primary: bool,
        exported: &dyn Fn(&str) -> bool,
        file_present: &dyn Fn(&str) -> bool,
    ) -> AuthState {
        match self {
            AuthSource::None | AuthSource::Login => AuthState::NotNeeded,
            AuthSource::Credential { env, file } => {
                if let Some(name) = env.iter().find(|name| exported(name)) {
                    return AuthState::Present { via: name.clone() };
                }
                match file {
                    Some(path) if for_primary && file_present(path) => {
                        AuthState::Present { via: path.clone() }
                    }
                    _ => AuthState::Missing,
                }
            }
        }
    }
}

/// Why an agent's settings cannot be resolved.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EngineError {
    /// No `agents.<name>`.
    AgentNotFound { name: String },
    /// The agent (or the default) names an engine no adapter declares.
    UnknownEngine { engine: String, known: Vec<String> },
    /// A setting no layer can supply as text.
    Setting { path: String, reason: String },
    /// The configuration could not be re-evaluated for another engine.
    Config(crate::error::ConfigError),
}

impl From<crate::error::ConfigError> for EngineError {
    fn from(error: crate::error::ConfigError) -> EngineError {
        EngineError::Config(error)
    }
}

impl From<EvaluateError> for EngineError {
    fn from(error: EvaluateError) -> EngineError {
        match error {
            EvaluateError::AgentNotFound { name } => EngineError::AgentNotFound { name },
            EvaluateError::Config(e) => EngineError::Config(e),
            EvaluateError::Decode { path, reason } => EngineError::Setting { path, reason },
        }
    }
}

/// An agent's settings as they will be used, each with the layer that said it.
#[derive(Clone, PartialEq, Debug)]
pub struct Effective {
    pub agent: String,
    pub engine: Sourced<String>,
    /// `None` is the engine's own default: no flag is passed.
    pub model: Option<Sourced<String>>,
    /// `None` is the engine's own default: no flag is passed.
    pub effort: Option<Sourced<String>>,
    /// The engine's own permissions document, as the agent's block for the
    /// engine wrote it (owner rulings 135, 137: copied verbatim, never
    /// checked), else the engine's default document; `None` is no document,
    /// and nothing is passed.
    pub permissions: Option<Sourced<Value>>,
    pub runtime: Sourced<String>,
    /// The key the runtime was read at (`agents.<a>.runtime.use`,
    /// `engines.<e>.runtime.use`, `runtime.use`).
    pub runtime_at: String,
    pub runtime_override: Override,
    /// The variables a launch gives the engine through templates: the engine
    /// block's, the selected credential type's, then the agent's own added
    /// (ruling 66, per key). Its layer is the highest that said any of them.
    pub env: Sourced<Vec<String>>,
    /// Each variable of `env`, in its order, with the layer that said it.
    pub env_keys: Vec<Sourced<String>>,
    /// The entries behind `env_keys`, in the same order: the variable the
    /// engine receives and the template that says where its value comes from.
    pub env_entries: Vec<Entry>,
    pub command: Sourced<String>,
    pub session_home: Sourced<String>,
    /// Whether the agent's own binding says the session home (else its
    /// engine block, or nobody does).
    pub session_home_by_agent: bool,
    pub auth: Sourced<AuthSource>,
    /// The credential type in force (`auth.use`), when a layer selects one.
    pub auth_use: Option<Sourced<String>>,
    /// How long an ask of the engine waits for an answer, as written (a span
    /// or `now`): the default layer's unless another says.
    /// [`span_of`] reads it.
    pub approval_timeout: Sourced<String>,
    /// The host loopback ports a containerised run may reach
    /// (`network.host_ports`, the agent's else its engine block's); none is
    /// the default: the host's loopback stays closed.
    pub host_ports: Sourced<Vec<u16>>,
}

/// The settings agent `agent` runs with on its own engine, over the
/// evaluated config `config`.
pub fn effective(config: &Evaluated, agent: &str) -> Result<Effective, EngineError> {
    resolve(config, agent, None)
}

/// The settings agent `agent` runs with on `engine` (`run --engine`, owner
/// ruling 57): its block for that engine (else the engine's defaults: no
/// model, no effort, the engine's default permissions document), its own
/// runtime (engine-neutral), its env merged with that engine's (ruling 66),
/// and that engine's block for the rest.
pub fn effective_on(
    config: &Evaluated,
    agent: &str,
    engine: &str,
) -> Result<Effective, EngineError> {
    resolve(config, agent, Some(engine))
}

/// The engines agent `agent` has a block for, in the config's order.
pub fn agent_blocks(config: &Evaluated, agent: &str) -> Vec<String> {
    match config.said_at(&path!("agents.{agent}.engine")) {
        Some(Value::Map(blocks)) => blocks
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| name != "use")
            .collect(),
        _ => Vec::new(),
    }
}

/// The engine `agent`'s binding names, with its layer; none where it names none.
fn bound_engine(config: &Evaluated, agent: &str) -> Result<Option<Sourced<String>>, EngineError> {
    Ok(config
        .optional(&path!("agents.{agent}.engine.use"))?
        .map(|said| said_of(config, &said)))
}

fn said_of<T: Clone>(config: &Evaluated, said: &Said<T>) -> Sourced<T> {
    Sourced::of((**said).clone(), config.layer_of(said))
}

fn resolve(config: &Evaluated, agent: &str, on: Option<&str>) -> Result<Effective, EngineError> {
    config.require(agent)?;
    let named = bound_engine(config, agent)?;
    // The engine the run is on, and the evaluation that has the agent on it:
    // an engine asked for is the run's (the `--engine` layer says it); the
    // default engine, for an agent that names none, is said by the default.
    let (engine, layer) = match (on, named) {
        (Some(asked), Some(own)) if own.value == asked => (own, None),
        (Some(asked), _) => (
            Sourced::of(asked.to_string(), LAYER_ENGINE),
            Some(LAYER_ENGINE),
        ),
        (None, Some(own)) => (own, None),
        (None, None) => {
            return Err(EngineError::Setting {
                path: format!("agents.{agent}.engine.use"),
                reason: NOT_SET.to_string(),
            })
        }
    };
    declared(config, &engine.value)?;
    let cfg = match layer {
        Some(layer) => config.bound_to(agent, &engine.value, layer)?,
        None => config.clone(),
    };
    let name = engine.value.clone();
    let own = |key: &str| -> Result<Option<Sourced<String>>, EngineError> {
        let at = path!("agents.{agent}.engine.{name}.{key}");
        Ok(non_empty(
            cfg.optional(&at)?.map(|said| said_of(&cfg, &said)),
        ))
    };

    let (runtime, runtime_at, runtime_override) = runtime_of(&cfg, agent, &name)?;
    let (env, env_keys, env_entries) = env_of(&cfg, agent)?;
    let approval_timeout = required(&cfg, agent, "approval_timeout")?;
    let host_ports = host_ports_of(&cfg, agent)?;
    let auth_use = non_empty(
        cfg.optional(&path!("agents.{agent}.#engine.auth.use"))?
            .map(|said| said_of(&cfg, &said)),
    );
    let auth = auth_of(&cfg, agent, &name, auth_use.as_ref())?;

    Ok(Effective {
        agent: agent.to_string(),
        model: own("model")?,
        effort: own("effort")?,
        permissions: permissions_of(&cfg, agent, &name),
        runtime,
        runtime_at,
        runtime_override,
        env,
        env_keys,
        env_entries,
        command: required(&cfg, agent, "command")?,
        session_home: required(&cfg, agent, "session_home")?,
        session_home_by_agent: cfg
            .optional(&path!("agents.{agent}.session_home"))?
            .is_some(),
        auth,
        auth_use,
        approval_timeout,
        host_ports,
        engine,
    })
}

/// The agent's `network.host_ports`, each a port number.
fn host_ports_of(cfg: &Evaluated, agent: &str) -> Result<Sourced<Vec<u16>>, EngineError> {
    let at = path!("agents.{agent}.#engine.network.host_ports");
    let refused = |reason: &str| EngineError::Setting {
        path: format!("agents.{agent}.#engine.network.host_ports"),
        reason: reason.to_string(),
    };
    let Some(Value::Seq(items)) = cfg.value_at(&at) else {
        return Ok(Sourced::of(Vec::new(), LAYER_DEFAULT));
    };
    let ports = items
        .iter()
        .map(|item| {
            item.text()
                .and_then(|text| text.parse::<u16>().ok())
                .ok_or_else(|| refused(PORT_RANGE))
        })
        .collect::<Result<Vec<u16>, EngineError>>()?;
    let layer = cfg
        .top_layer(&at)
        .unwrap_or_else(|| LAYER_DEFAULT.to_string());
    Ok(Sourced::of(ports, &layer))
}

/// Why a host port is refused where it is read.
const PORT_RANGE: &str = "a port is a whole number from 1 to 65535";

/// `engine` is one an adapter declares.
fn declared(config: &Evaluated, engine: &str) -> Result<(), EngineError> {
    match config.declared().engine(engine) {
        Some(_) => Ok(()),
        None => Err(EngineError::UnknownEngine {
            engine: engine.to_string(),
            known: config
                .declared()
                .names()
                .into_iter()
                .map(ToString::to_string)
                .collect(),
        }),
    }
}

/// The engine setting `key` of `agent`, which the default layer says when no
/// other does: an error where nothing does.
fn required(cfg: &Evaluated, agent: &str, key: &str) -> Result<Sourced<String>, EngineError> {
    let at = path!("agents.{agent}.#engine.{key}");
    Ok(said_of(cfg, &cfg.setting(&at)?))
}

/// A setting an empty text says nothing of.
fn non_empty(said: Option<Sourced<String>>) -> Option<Sourced<String>> {
    said.filter(|said| !said.value.is_empty())
}

/// The permissions document of the agent's block for `engine`, as written
/// (or the default layer's document), with the highest layer that said any of
/// it.
fn permissions_of(cfg: &Evaluated, agent: &str, engine: &str) -> Option<Sourced<Value>> {
    let at = path!("agents.{agent}.engine.{engine}.permissions");
    let document = cfg.value_at(&at)?;
    let layer = cfg
        .top_layer(&at)
        .unwrap_or_else(|| LAYER_DEFAULT.to_string());
    Some(Sourced {
        value: document,
        layer,
    })
}

/// The credential source of `agent` on `engine`: the selected type's
/// variables (the keys of its `env`, or the type's built-in variables when
/// its block names none), a login's file, `none`. The type is the default
/// layer's (the first the engine's adapter declares) where no other layer
/// selects one.
fn auth_of(
    cfg: &Evaluated,
    agent: &str,
    engine: &str,
    selected: Option<&Sourced<String>>,
) -> Result<Sourced<AuthSource>, EngineError> {
    let Some(kind) = selected else {
        return Ok(Sourced::of(AuthSource::None, LAYER_DEFAULT));
    };
    let source = match kind.value.as_str() {
        "none" => AuthSource::None,
        "login" => {
            let file = cfg.optional(&path!("agents.{agent}.#engine.auth.login.file"))?;
            match file.map(|said| (*said).clone()).filter(|f| !f.is_empty()) {
                Some(file) => AuthSource::Credential {
                    env: Vec::new(),
                    file: Some(file),
                },
                None => AuthSource::Login,
            }
        }
        other => {
            let named = match cfg.value_at(&path!("agents.{agent}.#engine.auth.#used.env")) {
                // a key that is no variable name is never echoed: the schema
                // refuses it where the config is loaded
                Some(Value::Map(entries)) => entries
                    .into_iter()
                    .map(|(name, _)| name)
                    .filter(|name| is_env_name(name))
                    .collect(),
                _ => Vec::new(),
            };
            let env = if named.is_empty() {
                builtin_variables(engine, other)
                    .into_iter()
                    .map(ToString::to_string)
                    .collect()
            } else {
                named
            };
            AuthSource::Credential { env, file: None }
        }
    };
    Ok(Sourced::of(source, &kind.layer))
}

/// The names, the layer of each and the entries of a launch's environment.
type EnvOf = (Sourced<Vec<String>>, Vec<Sourced<String>>, Vec<Entry>);

/// A launch's environment: the composed `#env`, each entry with the layer
/// that said it. An entry whose template does not parse is left out: the
/// schema refuses it where the config is loaded.
fn env_of(cfg: &Evaluated, agent: &str) -> Result<EnvOf, EngineError> {
    let mut keys = Vec::new();
    let mut entries = Vec::new();
    let mut highest: Option<Origin> = None;
    for (variable, said) in cfg.env(agent)? {
        let Ok(template) = Template::parse(&said) else {
            continue;
        };
        highest = highest.max(Some(said.origin()));
        keys.push(Sourced::of(variable.clone(), cfg.layer_of(&said)));
        entries.push(Entry { variable, template });
    }
    let layer = highest.map_or(LAYER_DEFAULT, |origin| cfg.graph().layer_name(origin));
    let env = Sourced::of(keys.iter().map(|k| k.value.clone()).collect(), layer);
    Ok((env, keys, entries))
}

/// The runtime an agent runs in: its own, exactly, else the engine block's,
/// else the project's, else the host; and what its own replaced.
fn runtime_of(
    cfg: &Evaluated,
    agent: &str,
    engine: &str,
) -> Result<(Sourced<String>, String, Override), EngineError> {
    let read = |at: Path| -> Result<Option<(Sourced<String>, String)>, EngineError> {
        let said = cfg.optional(&at)?.map(|said| said_of(cfg, &said));
        Ok(non_empty(said).map(|said| (said, at.to_string())))
    };
    let below = match read(path!("engines.{engine}.runtime.use"))? {
        Some((said, _)) => Some((said, path!("engines.{engine}.runtime").to_string())),
        None => read(path!("runtime.use"))?.map(|(said, _)| (said, path!("runtime").to_string())),
    };
    let (below_said, below_key) = below.ok_or_else(|| EngineError::Setting {
        path: "runtime.use".to_string(),
        reason: NOT_SET.to_string(),
    })?;
    let below_at = format!("{below_key}.use");
    let Some((own, own_at)) = read(path!("agents.{agent}.runtime.use"))? else {
        return Ok((below_said, below_at, Override::Inherited));
    };
    let kept = match runtime_change(&below_said.value, &own.value) {
        None => Override::Restated,
        Some(change) => Override::Replaced {
            replaced: below_said,
            replaced_key: below_key,
            change,
        },
    };
    Ok((own, own_at, kept))
}

/// What a launch of an engine is told of how to run it: the engine block's
/// `command` and `auth`, the effective `session_home` (the agent's, else the
/// engine block's), and the `env` entries (the engine's merged with the
/// launching agent's) beneath the defaults ([`DEFAULT_ENV`]). A source, never
/// a value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Drive {
    pub command: String,
    pub session_home: String,
    pub auth: Sourced<AuthSource>,
    pub env: Vec<Entry>,
    /// How long an ask of the engine waits for an answer (OD-41); zero is
    /// `now`, every ask denied at once (D16).
    pub approval_timeout: Duration,
    /// The host loopback ports a containerised run may reach.
    pub host_ports: Vec<u16>,
}

impl Default for Drive {
    fn default() -> Drive {
        Drive {
            command: String::new(),
            session_home: defaults::SESSION_HOME.to_string(),
            auth: Sourced::of(AuthSource::None, LAYER_DEFAULT),
            env: Vec::new(),
            approval_timeout: APPROVAL_TIMEOUT_DEFAULT,
            host_ports: Vec::new(),
        }
    }
}

impl From<&Effective> for Drive {
    /// An agent's launch: the engine's `env` merged with its own (ruling 66),
    /// the engine's other keys.
    fn from(effective: &Effective) -> Drive {
        Drive {
            command: effective.command.value.clone(),
            session_home: effective.session_home.value.clone(),
            auth: effective.auth.clone(),
            env: with_defaults(effective.env_entries.clone()),
            approval_timeout: span_of(&effective.approval_timeout.value),
            host_ports: effective.host_ports.value.clone(),
        }
    }
}

/// A launch with no agent (hand-assembled): `engine`'s own block alone.
pub fn engine_drive(config: &Evaluated, engine: &str) -> Result<Drive, EngineError> {
    Ok(Drive::from(&engine_settings(config, engine)?))
}

/// The probe agent an engine's own settings are read through: an agent that
/// says nothing but its engine.
const PROBE: &str = "(engine)";

/// What every agent of `engine` shares, each with the layer that said it: the
/// settings of [`effective`] for an agent that says nothing itself, so only
/// the engine block and the defaults speak. `model` and `effort` are then
/// `None` and `permissions` the engine's default document.
pub fn engine_settings(config: &Evaluated, engine: &str) -> Result<Effective, EngineError> {
    declared(config, engine)?;
    let probe = config.bound_to(PROBE, engine, LAYER_PROBE)?;
    effective(&probe, PROBE)
}

/// The engines the agents are bound to, each once, in agent-name order; the
/// default engine when no agent is declared.
pub fn engines_in_use(config: &Evaluated) -> Vec<String> {
    let mut named: Vec<(String, String)> = match config.value_at(&path!("agents")) {
        Some(Value::Map(agents)) => agents
            .into_iter()
            .map(|(name, body)| {
                let engine = body
                    .entry("engine")
                    .and_then(|engine| engine.entry("use"))
                    .and_then(Value::text)
                    .filter(|engine| !engine.is_empty())
                    .unwrap_or_else(|| DEFAULT_ENGINE.to_string());
                (name, engine)
            })
            .collect(),
        _ => Vec::new(),
    };
    named.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<String> = Vec::new();
    for (_, engine) in named {
        if !out.contains(&engine) {
            out.push(engine);
        }
    }
    if out.is_empty() {
        out.push(DEFAULT_ENGINE.to_string());
    }
    out
}

/// The entries every engine's launch has beneath its config, a lowest layer
/// that a config entry of the same variable replaces: each is a template over
/// what ctxloom provides, so no tool is named in the launch itself (the
/// launch resolves templates and knows no companion).
///
/// `TASKLOOM_HOME`: an engine's HOME is its session home (owner ruling 112),
/// so a companion that keeps durable state under `~` would see an empty world
/// in every session; this gives it the user's own store, as `tool_homes` did
/// before it (task dragonish-clubhouse).
pub const DEFAULT_ENV: &[(&str, &str)] = &[("TASKLOOM_HOME", "${ctxloom:taskloom_home}")];

/// `entries` over [`DEFAULT_ENV`], key by key.
fn with_defaults(entries: Vec<Entry>) -> Vec<Entry> {
    let mut all: Vec<Entry> = DEFAULT_ENV
        .iter()
        .filter(|(variable, _)| !entries.iter().any(|e| e.variable == *variable))
        .filter_map(|(variable, template)| {
            Template::parse(template).ok().map(|template| Entry {
                variable: (*variable).to_string(),
                template,
            })
        })
        .collect();
    all.extend(entries);
    all
}

/// An `approval_timeout` as written, as a span: `now` is zero (D16); one
/// that does not read is [`APPROVAL_TIMEOUT_DEFAULT`].
pub fn span_of(text: &str) -> Duration {
    duration_text::parse(text).unwrap_or(APPROVAL_TIMEOUT_DEFAULT)
}

/// Ruling 46: what a PROJECT layer may not say. `command` (of an engine block
/// and of an agent) and `auth.login.file` are honoured only from the home-layer
/// config, `session_home: host` only through a trust check no layer reading
/// can make, every `network` (it opens the host's loopback to the agent), and every `env` (an engine's, an agent's, a credential type's) is
/// held back until the user trusts the project: each is taken out of `layer`
/// and its dotted path returned with what it said (a value that is no text, as
/// empty), so the loader can warn and a trust's preview can show it (step 8
/// U1). Nothing else is touched.
pub fn strip_project_only(layer: &mut Value) -> Vec<(String, String)> {
    let mut removed = Vec::new();
    for section in ["agents", "engines"] {
        let Some(Value::Map(blocks)) = entry_mut(layer, section) else {
            continue;
        };
        for (name, block) in blocks.iter_mut() {
            strip_block(block, &format!("{section}.{name}"), &mut removed);
        }
    }
    removed
}

fn said(value: Option<&Value>) -> String {
    value.and_then(Value::text).unwrap_or_default()
}

/// One engine block or agent binding of a project layer, `place` its path.
fn strip_block(block: &mut Value, place: &str, removed: &mut Vec<(String, String)>) {
    let at = |key: &str| format!("{place}.{key}");
    if let Some(command) = remove(block, "command") {
        removed.push((at("command"), said(Some(&command))));
    }
    if block.entry("session_home").and_then(Value::text).as_deref() == Some("host") {
        remove(block, "session_home");
        removed.push((at("session_home"), "host".to_string()));
    }
    removed.extend(take_ports(block, place));
    removed.extend(take_env(block, place));
    let Some(auth @ Value::Map(_)) = entry_mut(block, "auth") else {
        return;
    };
    if let Some(Value::Map(types)) = Some(&mut *auth) {
        for (kind, variant) in types.iter_mut() {
            if kind == "use" {
                continue;
            }
            removed.extend(take_env(variant, &at(&format!("auth.{kind}"))));
            if let Some(file) = remove(variant, "file") {
                removed.push((at(&format!("auth.{kind}.file")), said(Some(&file))));
            }
        }
        types.retain(|(kind, variant)| kind == "use" || !is_empty_map(variant));
    }
    if matches!(auth, Value::Map(entries) if entries.is_empty()) {
        remove(block, "auth");
    }
}

/// A project may not open the host's loopback to its own agents: its
/// `network` is taken out, and the ports it asked for returned as
/// `<place>.network.host_ports` saying them, comma separated.
fn take_ports(block: &mut Value, place: &str) -> Vec<(String, String)> {
    let Some(network) = block.entry("network") else {
        return Vec::new();
    };
    let ports = match network.entry("host_ports") {
        Some(Value::Seq(items)) => items
            .iter()
            .filter_map(Value::text)
            .collect::<Vec<_>>()
            .join(","),
        _ => String::new(),
    };
    remove(block, "network");
    vec![(format!("{place}.network.host_ports"), ports)]
}

/// An engine block's, an agent's or a credential type's `env` entries, taken
/// out of a project layer (they join the settings held back until the user
/// trusts the project: a rename or a composed value would hand an engine what
/// her environment holds): each as `<place>.env.<VARIABLE>`, saying where its
/// value comes from, never a value or a literal's text.
fn take_env(block: &mut Value, place: &str) -> Vec<(String, String)> {
    let Some(Value::Map(entries)) = block.entry("env") else {
        return Vec::new();
    };
    let removed = entries
        .iter()
        .map(|(variable, template)| {
            let from = template
                .text()
                .and_then(|text| Template::parse(&text).ok())
                .map_or_else(String::new, |t| t.from());
            (format!("{place}.env.{variable}"), from)
        })
        .collect();
    remove(block, "env");
    removed
}

#[cfg(test)]
#[path = "engines.test.rs"]
mod tests;
