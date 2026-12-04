//! The engines block and an agent's effective settings.
//!
//! Owner rulings 40-44 (2026-11-09): `model`, `effort` and `permissions` are an
//! AGENT's settings; the `engines.<engine>` block holds what is cross-agent:
//! `command`, `auth`, and the default `runtime`, `session_home` and
//! `env` an agent may override (`session_home`: owner ruling of 2026-11-13,
//! superseding 44(b) for this key). An unset `model` / `effort` passes no flag;
//! `permissions` is the engine's own document, passed to it verbatim (owner
//! rulings 133-139), with ctxloom's default document for claude
//! ([`default_permissions`]) when the agent writes none. Everything here is a pure
//! function of the merged config tree: [`effective`] answers "what does this
//! agent run with, and which layer said so", [`runtime_change`] is the
//! isolation guard, [`AuthSource`] is where an engine's credential comes from
//! (a source, never a value). [`approval_timeout_of`] is how long an ask of
//! the engine's child waits (OD-41, D16).
//!
use std::cmp::Ordering;
use std::time::Duration;

use angzarr_yaml::Value;
use env_template::{Entry, Template};
use isolation_axes::Runtime;

/// How long an ask waits for an answer when its engine's block says no
/// `approval_timeout` (OD-41): 300 seconds.
pub const APPROVAL_TIMEOUT_DEFAULT: Duration = Duration::from_secs(300);

/// [`APPROVAL_TIMEOUT_DEFAULT`] as the config's grammar writes it, for a
/// listing that shows the value with its layer.
pub const APPROVAL_TIMEOUT_DEFAULT_TEXT: &str = "5m";

/// Which layer said a value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// The agent binding (`agents.<name>.<key>`).
    Agent,
    /// The engine block (`engines.<engine>.<key>`).
    Engine,
    /// The project-wide key (`runtime:`).
    Project,
    /// Nothing said it: ctxloom's built-in.
    Default,
}

impl Source {
    /// The word `engine show` and `agent show` print: `agent`, `engine`,
    /// `project` or `default`.
    pub fn word(self) -> &'static str {
        match self {
            Source::Agent => "agent",
            Source::Engine => "engine",
            Source::Project => "project",
            Source::Default => "default",
        }
    }
}

/// A value and the layer that said it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sourced<T> {
    pub value: T,
    pub source: Source,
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
        change: Change,
    },
}

/// Where an engine's credential comes from. A SOURCE, never a secret.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AuthSource {
    /// The engine needs no credential (`auth: none`).
    None,
    /// `auth: login`: the human's own login is shared in place; nothing is
    /// read from the environment.
    Login,
    /// `auth: token`: the engine's built-in variables (resolved by
    /// [`effective`] to [`AuthSource::builtin`]).
    Token,
    /// Any one of the named variables, non-empty, authenticates; and/or a
    /// credentials file, which only the human's own primary session may share.
    Credential {
        env: Vec<String>,
        file: Option<String>,
    },
}

/// Why an `auth` value is refused. It never carries the offending text: a
/// secret written where a name belongs must not be echoed back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AuthError {
    /// `auth:` is neither `none` nor a mapping.
    Shape,
    /// A key other than `env` and `file`.
    UnknownKey { key: String },
    /// A mapping with neither `env` nor `file`.
    Empty,
    /// The `index`th `env` entry is not an environment variable NAME
    /// (`[A-Za-z_][A-Za-z0-9_]*`): a value, or a flag, was written there.
    NotAName { index: usize },
    /// `file` is empty.
    EmptyFile,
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

impl AuthSource {
    /// Read the value of an `auth:` key.
    pub fn parse(value: &Value) -> Result<AuthSource, AuthError> {
        let entries = match value {
            Value::Scalar(word) => {
                return match word.as_str() {
                    "none" => Ok(AuthSource::None),
                    "login" => Ok(AuthSource::Login),
                    "token" => Ok(AuthSource::Token),
                    _ => Err(AuthError::Shape),
                }
            }
            Value::Map(entries) => entries,
            _ => return Err(AuthError::Shape),
        };
        if let Some((key, _)) = entries.iter().find(|(k, _)| k != "env" && k != "file") {
            return Err(AuthError::UnknownKey { key: key.clone() });
        }
        if entries.is_empty() {
            return Err(AuthError::Empty);
        }
        let mut env = Vec::new();
        if let Some(named) = value.get("env") {
            let one = [named.clone()];
            let names = match named {
                Value::Seq(names) => names.as_slice(),
                _ => &one,
            };
            for (index, name) in names.iter().enumerate() {
                match name.as_str() {
                    Some(name) if is_env_name(name) => env.push(name.to_string()),
                    _ => return Err(AuthError::NotAName { index }),
                }
            }
        }
        let file = match value.get("file") {
            None => None,
            Some(path) => match path.as_str() {
                Some(path) if !path.is_empty() => Some(path.to_string()),
                _ => return Err(AuthError::EmptyFile),
            },
        };
        Ok(AuthSource::Credential { env, file })
    }

    /// The built-in source of `engine`: claude-code takes
    /// `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY`; opencode the keys of
    /// its Anthropic and OpenAI providers (owner rulings 69 and 79; each
    /// optional, see [`AuthSource::required`]); the mocks need none.
    pub fn builtin(engine: &str) -> AuthSource {
        let env = match engine {
            "claude-code" => vec!["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
            "opencode" => vec!["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
            _ => return AuthSource::None,
        };
        AuthSource::Credential {
            env: env.into_iter().map(ToString::to_string).collect(),
            file: None,
        }
    }

    /// Whether a run is refused for lacking the credential of `engine`'s
    /// built-in source: opencode's keys are optional (a keyless run, on its
    /// free models, is allowed); every other source is required. Not
    /// user-visible.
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
            // `token` is spelled out by `effective`; unresolved it names
            // nothing to find.
            AuthSource::Token => AuthState::Missing,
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
    /// The agent (or the default) names an engine this build does not know.
    UnknownEngine { engine: String, known: Vec<String> },
    /// The engine block's `auth` is refused.
    Auth { engine: String, why: AuthError },
}

/// An agent's settings as they will be used, each with the layer that said it.
#[derive(Clone, PartialEq, Eq, Debug)]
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
    pub runtime_override: Override,
    /// The variables a launch gives the engine through templates: the engine
    /// block's, then the agent's own added (owner ruling 66: merged key by
    /// key, an agent's entry of a key replacing the engine's whole). Its
    /// source is the highest layer that said any of them.
    pub env: Sourced<Vec<String>>,
    /// Each variable of `env`, in its order, with the layer that said it (a
    /// variable both say is the agent's).
    pub env_keys: Vec<Sourced<String>>,
    /// The entries behind `env_keys`, in the same order: the variable the
    /// engine receives and the template that says where its value comes from.
    pub env_entries: Vec<Entry>,
    pub command: Sourced<String>,
    pub session_home: Sourced<String>,
    pub auth: Sourced<AuthSource>,
    /// How long an ask of the engine waits for an answer, as written (a span
    /// or `now`): the engine block's (no agent overrides it), else
    /// [`APPROVAL_TIMEOUT_DEFAULT_TEXT`]. [`span_of`] reads it.
    pub approval_timeout: Sourced<String>,
}

/// The settings agent `agent` runs with on its own engine, over the merged
/// config `config`.
pub fn effective(config: &Value, agent: &str) -> Result<Effective, EngineError> {
    resolve(config, agent, None)
}

/// The settings agent `agent` runs with on `engine` (`run --engine`, owner
/// ruling 57): its block for that engine (else the engine's defaults: no
/// model, no effort, the engine's default permissions document), its own runtime
/// (engine-neutral), its env merged with that engine's (ruling 66), and that
/// engine's block for the rest.
pub fn effective_on(config: &Value, agent: &str, engine: &str) -> Result<Effective, EngineError> {
    resolve(config, agent, Some(engine))
}

/// The agent's own block for `engine` (`agents.<agent>.engines.<engine>`).
fn agent_block<'a>(binding: &'a Value, engine: &str) -> Option<&'a Value> {
    binding.get("engines").and_then(|blocks| blocks.get(engine))
}

/// The engines agent `agent` has a block for, in the config's order.
pub fn agent_blocks(config: &Value, agent: &str) -> Vec<String> {
    match config
        .get("agents")
        .and_then(|agents| agents.get(agent))
        .and_then(|binding| binding.get("engines"))
    {
        Some(Value::Map(blocks)) => blocks.iter().map(|(name, _)| name.clone()).collect(),
        _ => Vec::new(),
    }
}

fn resolve(config: &Value, agent: &str, on: Option<&str>) -> Result<Effective, EngineError> {
    let binding = config
        .get("agents")
        .and_then(|agents| agents.get(agent))
        .ok_or_else(|| EngineError::AgentNotFound {
            name: agent.to_string(),
        })?;
    // An engine asked for is the run's (said as the agent's); the default
    // engine asked for by an agent that names none is still the default.
    let engine = match (on, text_of(binding, "engine")) {
        (Some(asked), None) if asked == DEFAULT_ENGINE => default(asked.to_string()),
        (Some(asked), _) => agent_said(asked.to_string()),
        (None, Some(name)) => agent_said(name),
        (None, None) => default(DEFAULT_ENGINE.to_string()),
    };
    if !ENGINES.contains(&engine.value.as_str()) {
        return Err(EngineError::UnknownEngine {
            engine: engine.value,
            known: ENGINES.iter().map(ToString::to_string).collect(),
        });
    }
    let name = engine.value.clone();
    let block = config.get("engines").and_then(|engines| engines.get(&name));
    let from_block = |key: &str| block.and_then(|b| text_of(b, key));

    let own = agent_block(binding, &name);
    let from_own = |key: &str| own.and_then(|b| text_of(b, key)).map(agent_said);
    let permissions = match own.and_then(|b| b.get("permissions")) {
        Some(document) => Some(Sourced {
            value: document.clone(),
            source: Source::Agent,
        }),
        None => default_permissions(&name).map(|value| Sourced {
            value,
            source: Source::Default,
        }),
    };

    let (runtime, runtime_override) = runtime_of(config, binding, block);
    let (env, env_keys, env_entries) = env_of(
        block.and_then(|b| entries_of(b, "env")).unwrap_or_default(),
        entries_of(binding, "env").unwrap_or_default(),
    );

    let auth = engine_auth(config, &name).map_err(|why| EngineError::Auth {
        engine: name.clone(),
        why,
    })?;

    Ok(Effective {
        agent: agent.to_string(),
        model: from_own("model"),
        effort: from_own("effort"),
        permissions,
        runtime,
        runtime_override,
        env,
        env_keys,
        env_entries,
        command: from_block("command").map_or_else(
            || default(default_command(&name)),
            |value| Sourced {
                value,
                source: Source::Engine,
            },
        ),
        session_home: session_home_of(binding, block),
        auth,
        approval_timeout: approval_timeout_of(block),
        engine,
    })
}

/// The permissions document an agent that writes none for `engine` runs on:
/// for claude-code, `{defaultMode: acceptEdits}`, the mode ctxloom has
/// always started claude in (a design call of the passthrough, rulings
/// 133-139 leave the default unsaid: kept so an agent with no block runs as
/// before); no other engine has one. A block the agent writes replaces it
/// whole.
pub fn default_permissions(engine: &str) -> Option<Value> {
    (engine == "claude-code").then(|| {
        Value::Map(vec![(
            "defaultMode".to_string(),
            Value::Scalar("acceptEdits".to_string()),
        )])
    })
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
}

impl Default for Drive {
    fn default() -> Drive {
        Drive {
            command: String::new(),
            session_home: "session".to_string(),
            auth: default_source(AuthSource::None),
            env: Vec::new(),
            approval_timeout: APPROVAL_TIMEOUT_DEFAULT,
        }
    }
}

fn default_source(value: AuthSource) -> Sourced<AuthSource> {
    Sourced {
        value,
        source: Source::Default,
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
        }
    }
}

/// A launch with no agent (hand-assembled): `engine`'s own block alone.
pub fn engine_drive(config: &Value, engine: &str) -> Result<Drive, EngineError> {
    if !ENGINES.contains(&engine) {
        return Err(EngineError::UnknownEngine {
            engine: engine.to_string(),
            known: ENGINES.iter().map(ToString::to_string).collect(),
        });
    }
    let block = config
        .get("engines")
        .and_then(|engines| engines.get(engine));
    let auth = engine_auth(config, engine).map_err(|why| EngineError::Auth {
        engine: engine.to_string(),
        why,
    })?;
    Ok(Drive {
        command: block
            .and_then(|b| text_of(b, "command"))
            .unwrap_or_else(|| default_command(engine)),
        session_home: block
            .and_then(|b| text_of(b, "session_home"))
            .unwrap_or_else(|| "session".to_string()),
        auth,
        env: with_defaults(block.and_then(|b| entries_of(b, "env")).unwrap_or_default()),
        approval_timeout: span_of(&approval_timeout_of(block).value),
    })
}

/// What every agent of `engine` shares, each with the layer that said it: the
/// settings of [`effective`] for an agent that says nothing itself, so only
/// the engine block, the project and the defaults speak. `model` and `effort`
/// are then `None` and `permissions` the engine's default document.
pub fn engine_settings(config: &Value, engine: &str) -> Result<Effective, EngineError> {
    const PROBE: &str = "(engine)";
    let mut probe = config.clone();
    let bound = Value::Map(vec![(
        PROBE.to_string(),
        Value::Map(vec![(
            "engine".to_string(),
            Value::Scalar(engine.to_string()),
        )]),
    )]);
    *probe.entry("agents") = bound;
    effective(&probe, PROBE)
}

/// The credential source of `engine` over the merged config: its block's
/// `auth` (`token` spelled out as the engine's built-in variables), else the
/// engine's built-in source. Engine-wide: an agent cannot override it.
pub fn engine_auth(config: &Value, engine: &str) -> Result<Sourced<AuthSource>, AuthError> {
    let Some(value) = config
        .get("engines")
        .and_then(|engines| engines.get(engine))
        .and_then(|block| block.get("auth"))
    else {
        return Ok(Sourced {
            value: AuthSource::builtin(engine),
            source: Source::Default,
        });
    };
    Ok(Sourced {
        value: match AuthSource::parse(value)? {
            AuthSource::Token => AuthSource::builtin(engine),
            other => other,
        },
        source: Source::Engine,
    })
}

/// The engines the agents are bound to, each once, in agent-name order; the
/// default engine when no agent is declared.
pub fn engines_in_use(config: &Value) -> Vec<String> {
    let mut named: Vec<(&String, String)> = match config.get("agents") {
        Some(Value::Map(agents)) => agents
            .iter()
            .map(|(name, body)| {
                (
                    name,
                    text_of(body, "engine").unwrap_or_else(|| DEFAULT_ENGINE.to_string()),
                )
            })
            .collect(),
        _ => Vec::new(),
    };
    named.sort_by(|a, b| a.0.cmp(b.0));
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

/// The merged configuration of layers' texts, lowest first; a layer that does
/// not read adds nothing (the loader refuses it where it matters).
pub fn merged(layers: &[String]) -> Value {
    let read: Vec<Value> = layers
        .iter()
        .filter_map(|text| super::layer::read(text).ok())
        .map(|read| read.value)
        .collect();
    super::layer::merge_layers(&read)
}

/// Owner ruling 66, for entries: the engine block's, then the agent's own
/// added, key by key (the agent's entry of a variable replaces the engine's
/// whole, in the engine's place; there is no per-reference merging). The
/// list's source is the highest layer that said any of it.
fn env_of(
    engine: Vec<Entry>,
    agent: Vec<Entry>,
) -> (Sourced<Vec<String>>, Vec<Sourced<String>>, Vec<Entry>) {
    let mut keys: Vec<Sourced<String>> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for (said, source) in [(engine, Source::Engine), (agent, Source::Agent)] {
        for entry in said {
            match keys.iter().position(|key| key.value == entry.variable) {
                Some(at) => {
                    keys[at].source = source;
                    entries[at] = entry;
                }
                None => {
                    keys.push(Sourced {
                        value: entry.variable.clone(),
                        source,
                    });
                    entries.push(entry);
                }
            }
        }
    }
    let source = if keys.iter().any(|k| k.source == Source::Agent) {
        Source::Agent
    } else if keys.is_empty() {
        Source::Default
    } else {
        Source::Engine
    };
    let env = Sourced {
        value: keys.iter().map(|k| k.value.clone()).collect(),
        source,
    };
    (env, keys, entries)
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

/// The runtime an agent runs in: its own, exactly, else the engine block's,
/// else the project's, else the host; and what its own replaced.
fn runtime_of(
    config: &Value,
    binding: &Value,
    block: Option<&Value>,
) -> (Sourced<String>, Override) {
    let below = match (
        block.and_then(|b| text_of(b, "runtime")),
        text_of(config, "runtime"),
    ) {
        (Some(value), _) => Sourced {
            value,
            source: Source::Engine,
        },
        (None, Some(value)) => Sourced {
            value,
            source: Source::Project,
        },
        (None, None) => default(Runtime::HOST_WORD.to_string()),
    };
    let Some(value) = text_of(binding, "runtime") else {
        return (below, Override::Inherited);
    };
    let kept = match runtime_change(&below.value, &value) {
        None => Override::Restated,
        Some(change) => Override::Replaced {
            replaced: below,
            change,
        },
    };
    (agent_said(value), kept)
}

/// Whose home the engine runs on (owner ruling of 2026-11-13, superseding
/// ruling 44(b) for this key): the agent's own `session_home`, else the
/// engine block's, else a session home of its own. Engine-neutral, like the
/// runtime: `run --engine` keeps the agent's.
/// The engine block's `approval_timeout` as written (OD-41), else the
/// default. One that does not read as a span (a config read `--degraded`,
/// whose violation was said) is not said: the default stands.
pub fn approval_timeout_of(block: Option<&Value>) -> Sourced<String> {
    match block
        .and_then(|b| text_of(b, "approval_timeout"))
        .filter(|text| duration_text::parse(text).is_ok())
    {
        Some(value) => Sourced {
            value,
            source: Source::Engine,
        },
        None => default(APPROVAL_TIMEOUT_DEFAULT_TEXT.to_string()),
    }
}

/// An `approval_timeout` as written, as a span: `now` is zero (D16); one
/// that does not read is [`APPROVAL_TIMEOUT_DEFAULT`].
pub fn span_of(text: &str) -> Duration {
    duration_text::parse(text).unwrap_or(APPROVAL_TIMEOUT_DEFAULT)
}

fn session_home_of(binding: &Value, block: Option<&Value>) -> Sourced<String> {
    match (
        text_of(binding, "session_home"),
        block.and_then(|b| text_of(b, "session_home")),
    ) {
        (Some(value), _) => agent_said(value),
        (None, Some(value)) => Sourced {
            value,
            source: Source::Engine,
        },
        (None, None) => default("session".to_string()),
    }
}

/// Ruling 46: what a PROJECT layer may not say. `engines.<e>.command` and
/// `engines.<e>.auth.file` are honoured only from the home-layer config, and
/// `session_home: host` only through a trust check no layer reading can make:
/// each is taken out of `layer` and its dotted path returned with what it
/// said (a value that is no text, as empty), so the loader can warn and a
/// trust's preview can show it (step 8 U1). `session_home: host` is taken out at either level, an
/// agent's (`agents.<a>.session_home`) as an engine block's. Nothing else is
/// touched.
pub fn strip_project_only(layer: &mut Value) -> Vec<(String, String)> {
    let said = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let mut removed = Vec::new();
    if let Some(Value::Map(agents)) = layer.get_mut("agents") {
        for (agent, binding) in agents.iter_mut() {
            if binding.get("session_home").and_then(Value::as_str) == Some("host") {
                binding.remove("session_home");
                removed.push((format!("agents.{agent}.session_home"), "host".to_string()));
            }
            removed.extend(take_env(binding, &format!("agents.{agent}")));
        }
    }
    let Some(Value::Map(engines)) = layer.get_mut("engines") else {
        return removed;
    };
    for (engine, block) in engines.iter_mut() {
        let at = |key: &str| format!("engines.{engine}.{key}");
        if block.get("command").is_some() {
            removed.push((at("command"), said(block.get("command"))));
            block.remove("command");
        }
        if block.get("session_home").and_then(Value::as_str) == Some("host") {
            block.remove("session_home");
            removed.push((at("session_home"), "host".to_string()));
        }
        removed.extend(take_env(block, &format!("engines.{engine}")));
        if let Some(auth @ Value::Map(_)) = block.get_mut("auth") {
            if auth.get("file").is_some() {
                removed.push((at("auth.file"), said(auth.get("file"))));
                auth.remove("file");
            }
            if auth.as_map().is_some_and(<[_]>::is_empty) {
                block.remove("auth");
            }
        }
    }
    removed
}

/// An engine block's or an agent's `env` entries, taken out of a project
/// layer (they join the settings held back until the user trusts the project:
/// a rename or a composed value would hand an engine what her environment
/// holds): each as `<place>.env.<VARIABLE>`, saying where its value comes
/// from, never a value or a literal's text.
fn take_env(block: &mut Value, place: &str) -> Vec<(String, String)> {
    let Some(Value::Map(entries)) = block.get("env") else {
        return Vec::new();
    };
    let removed = entries
        .iter()
        .map(|(variable, template)| {
            let from = template
                .as_str()
                .and_then(|text| Template::parse(text).ok())
                .map_or_else(String::new, |t| t.from());
            (format!("{place}.env.{variable}"), from)
        })
        .collect();
    block.remove("env");
    removed
}

/// The engine an agent that names none is bound to.
pub const DEFAULT_ENGINE: &str = "claude-code";

/// The engines ctxloom drives (the schema's).
const ENGINES: &[&str] = super::schema::ENGINES;

/// The program `engine` runs when the engine block names none: claude's is
/// `claude`; every other engine's is its own name.
fn default_command(engine: &str) -> String {
    match engine {
        DEFAULT_ENGINE => "claude".to_string(),
        other => other.to_string(),
    }
}

fn default(value: String) -> Sourced<String> {
    Sourced {
        value,
        source: Source::Default,
    }
}

fn agent_said(value: String) -> Sourced<String> {
    Sourced {
        value,
        source: Source::Agent,
    }
}

/// A non-empty scalar under `key`.
fn text_of(from: &Value, key: &str) -> Option<String> {
    from.get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

/// The entries under `key` (a mapping of variable to template); a mapping
/// that is there but empty is still said. An entry whose template does not
/// parse is left out: the schema refuses it where the config is loaded.
fn entries_of(from: &Value, key: &str) -> Option<Vec<Entry>> {
    from.get(key).and_then(Value::as_map).map(|items| {
        items
            .iter()
            .filter_map(|(variable, template)| {
                let template = Template::parse(template.as_str()?).ok()?;
                Some(Entry {
                    variable: variable.clone(),
                    template,
                })
            })
            .collect()
    })
}

#[cfg(test)]
#[path = "engines.test.rs"]
mod tests;
