//! The layered configuration, loaded: the layers read, judged against the
//! schema, merged, overridden and given the shipped engine registry; and the
//! typed reading of what it says.

use ctxloom_ports::{ConfigFiles, LayerText, Scope, Source};
use library::compose::Premised;
use library::config::declared::Declared;
use library::config::engines;
use library::config::evaluated::{Evaluated, LAYER_ENV, LAYER_FLAGS};
use library::config::intake::{FileInput, Ingredients, HOME, PROJECT};
use library::config::read;
use library::config::schema::{self, Violation};
use library::config::value_ops;
use library::ConfigError;
use ply::{path, Path};
use tidemark_files::Value;
use tidemark_files::Value as Tree;

use client_args::Flags;

use crate::error::{AppError, Notice};
use crate::views::{AgentRow, McpRow};
use library::companion::State as CompanionState;

/// Where a session's outputs go when `output.dir` names nowhere: `ctxloom/`
/// in the project root (ruling 106), not gitignored, so they can be
/// committed.
pub const OUTPUT_DIR_DEFAULT: &str = "ctxloom/";

/// What `run` does with the project's dependencies at its start
/// (`sync.on_run`, owner rulings 59 and 60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnRun {
    /// Nothing: the dependencies are pulled by hand (`ctxloom deps pull`).
    None,
    /// Install what the profiles reference and is not installed (the
    /// default).
    Missing,
}

/// The configuration, read.
#[derive(Clone, Debug)]
pub struct Config {
    /// The layers as one graph, per key at every depth, each leaf knowing
    /// its layer: the defaults at the bottom, then the files, the
    /// environment's overrides and the flags'. Every reader of one setting,
    /// and what an agent's settings are resolved from.
    pub evaluated: Evaluated,
    /// What the files set, home and project merged (`config show --raw`):
    /// no override of the environment's or the flags', no default.
    pub raw: Evaluated,
    pub source: Source,
    /// The project-only settings the project layer said and an untrusted
    /// project holds back (ruling 46's keys): their dotted paths, in the
    /// order they were found. Empty for a trusted project.
    pub held_back: Vec<String>,
}

/// One file layer read, judged and ready for the graph.
struct Judged {
    input: FileInput,
}

/// Load the configuration: the files read through tidemark (stamp, upcast),
/// laid in ply's graph with the environment's overrides, the flags'
/// overrides, and the shipped registry under what they leave.
pub fn load(
    files: &dyn ConfigFiles,
    environ: &[(String, String)],
    flags: &Flags,
    declared: &Declared,
    notices: &mut Vec<Notice>,
) -> Result<Config, AppError> {
    if let Some(root) = files.ignored_root() {
        notices.push(Notice::RootIgnored { root });
    }
    let layers = files.layers().map_err(AppError::Cause)?;
    let mut found = Found::default();
    let mut judged: Vec<Judged> = Vec::new();
    for layer in &layers {
        judged.extend(judge_layer(
            files, layer, flags, declared, &mut found, notices,
        )?);
    }
    let Found {
        violations,
        shape_failure,
        held_back,
    } = found;
    if !violations.is_empty() && !flags.degraded {
        return Err(refused(&violations));
    }
    let ingredients = Ingredients {
        files: judged.into_iter().map(|j| j.input).collect(),
        environ: environ.to_vec(),
        config_set: flags.config_set.clone(),
        declared: declared.clone(),
    };
    let files_only = Ingredients {
        environ: Vec::new(),
        config_set: Vec::new(),
        ..ingredients.clone()
    };
    let with_env = Ingredients {
        config_set: Vec::new(),
        ..ingredients.clone()
    };
    let raw = evaluate(&files_only, flags, notices)?;
    // `--raw` (GetConfig's SET): what the layers set, home and project
    // merged, before any override or default (owner ruling 2026-11-17).
    let env_graph = evaluate(&with_env, flags, notices)?;
    let full = evaluate(&ingredients, flags, notices)?;
    // What intake refused (a variable that names two keys, a flag with no
    // `=`) is said, never silent; the rest is read.
    for refusal in ingredients.intake(None, &mut |_, _| {}).errors {
        notices.push(Notice::ConfigOverrideProblem {
            cause: coded_diagnostic::Report::of(&refusal),
        });
    }
    // What an override added to what the schema refuses is the override's:
    // the environment's are said and set anyway (Go's overlay); a
    // `--config-set` the schema refuses is refused as a layer saying it is,
    // named `--config-set`, unless `--degraded`.
    let before = schema::validate(&raw.said_tree()?);
    let from_env = schema::validate(&env_graph.said_tree()?);
    for violation in from_env.iter().filter(|v| !before.contains(v)) {
        notices.push(Notice::Finding {
            text: violation.text(LAYER_ENV),
            remedy: remedy_of(violation).to_string(),
        });
    }
    let after = schema::validate(&full.said_tree()?);
    let added: Vec<Violation> = after
        .into_iter()
        .filter(|violation| !from_env.contains(violation))
        .collect();
    if !added.is_empty() && !flags.degraded {
        let texts: Vec<(Violation, String)> = added
            .into_iter()
            .map(|v| {
                let text = v.text(LAYER_FLAGS);
                (v, text)
            })
            .collect();
        return Err(refused(&texts));
    }
    let evaluated = reduced_when_unreadable(full, shape_failure, declared)?;
    if !shape_failure {
        check_infrastructure(&evaluated)?;
    }
    Ok(Config {
        evaluated,
        raw,
        source: files.source(),
        held_back,
    })
}

/// What judging the layers found: the violations, whether any is of shape,
/// and what an untrusted project holds back.
#[derive(Default)]
struct Found {
    violations: Vec<(Violation, String)>,
    shape_failure: bool,
    held_back: Vec<String>,
}

/// One layer read, judged against the schema and the trust rules, and made
/// ready for the graph; none for a file with no keys.
fn judge_layer(
    files: &dyn ConfigFiles,
    layer: &LayerText,
    flags: &Flags,
    declared: &Declared,
    found_all: &mut Found,
    notices: &mut Vec<Notice>,
) -> Result<Option<Judged>, AppError> {
    let is_project = files.project_layer_path().as_deref() == Some(layer.path.as_str());
    let Some(mut value) = read_layer(layer, notices)? else {
        return Ok(None);
    };
    // A project's config does not hand on a credential the engine's auth setting governs: the
    // entry is ignored, trusted or not, and said (R-env-ref-policy; only the home config may).
    if is_project {
        let governed = |engine: Option<&str>, variable: &str| match engine {
            Some(engine) => declared
                .engine(engine)
                .is_some_and(|e| e.governed_env.iter().any(|n| n == variable)),
            None => declared
                .engines
                .iter()
                .any(|e| e.governed_env.iter().any(|n| n == variable)),
        };
        for (path, variable) in schema::take_governed_env(&mut value, &governed) {
            notices.push(Notice::GovernedEnvInProject {
                path,
                variable,
                file: layer.path.clone(),
                home_file: files.layer_path(Scope::Home),
            });
        }
    }
    // A literal that looks like a secret in an `env` entry is said, in the
    // project's config as in the home's, and loaded as written: nothing
    // refuses or rewrites what the user wrote (R-secrets-warn-only). Judged
    // before anything is held back, so trusting changes nothing here.
    for path in schema::secret_literals(&value) {
        notices.push(Notice::EnvSecretLiteral {
            path,
            file: layer.path.clone(),
        });
    }
    if is_project && !flags.trusted {
        // A secret file a project's own entry names is never opened until
        // the project is trusted (the gate of its `.env`); the entry is
        // held back below with the rest of its `env`, and said by its own
        // code here.
        for path in schema::file_sources(&value) {
            notices.push(Notice::FileSourceUntrusted {
                path,
                file: layer.path.clone(),
            });
        }
        // Step 10a U7 (D7): held back until the user trusts the
        // project, and said by its typed notice.
        for (key, _) in engines::strip_project_only(&mut value) {
            found_all.held_back.push(key.clone());
            notices.push(Notice::UntrustedSetting {
                path: key,
                file: layer.path.clone(),
                home_file: files.layer_path(Scope::Home),
            });
        }
    }
    let mut home_only: Vec<Violation> = Vec::new();
    if is_project {
        // Refused, never merged (under --degraded, said and dropped).
        for key in schema::take_home_only(&mut value) {
            let reason = schema::home_only_at(&key).map_or("", |entry| entry.reason);
            if !flags.degraded {
                return Err(AppError::cause(ConfigError::HomeOnlyKeyInProjectLayer {
                    key,
                    path: layer.path.clone(),
                    reason: reason.to_string(),
                }));
            }
            home_only.push(Violation::Breaks {
                path: key,
                detail: format!(
                    "a project's config cannot set it ({}): {reason}",
                    files.layer_path(Scope::Home)
                ),
            });
        }
    }
    let found = found_in(layer, &value, home_only, flags.degraded, notices);
    found_all.shape_failure |= found.iter().any(Violation::is_shape);
    if flags.degraded {
        drop_unknown_keys(&mut value, &found);
    }
    found_all.violations.extend(found.into_iter().map(|v| {
        let text = v.text(&layer.path);
        (v, text)
    }));
    drop_engineless_agents(&mut value, &layer.path, notices);
    Ok(Some(Judged {
        input: FileInput {
            role: if is_project { PROJECT } else { HOME },
            path: layer.path.clone().into(),
            tree: Some(value),
        },
    }))
}

/// The graph of `ingredients`. A `use:` no adapter declares is refused; under
/// `--degraded` it is said and the layers are read without that judge (the
/// agent that names it is refused where it is resolved).
fn evaluate(
    ingredients: &Ingredients,
    flags: &Flags,
    notices: &mut Vec<Notice>,
) -> Result<Evaluated, AppError> {
    let make = |ingredients: Ingredients| {
        move |defaults| ingredients.intake(defaults, &mut |_, _| {}).builder
    };
    match Evaluated::over(make(ingredients.clone()), &ingredients.declared) {
        Ok(evaluated) => Ok(evaluated),
        Err(error @ ConfigError::UnknownVariant { .. }) if flags.degraded => {
            notices.push(Notice::ConfigOverrideProblem {
                cause: coded_diagnostic::Report::of(&error),
            });
            Ok(Evaluated::unjudged(
                make(ingredients.clone()),
                &ingredients.declared,
            )?)
        }
        Err(other) => Err(AppError::cause(other)),
    }
}

/// A function of ctxloom's own that runs an agent named in the config
/// (`infrastructure.<function>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Titling,
    Distilling,
}

impl Function {
    /// The key it is named by under `infrastructure`.
    pub fn key(self) -> &'static str {
        match self {
            Function::Titling => "titling",
            Function::Distilling => "distilling",
        }
    }
}

/// Every function the config can name an agent for must name one it declares.
fn check_infrastructure(config: &Evaluated) -> Result<(), AppError> {
    let Some(Value::Map(named)) = config.said_at(&path!("infrastructure")) else {
        return Ok(());
    };
    for (function, agent) in named {
        let Some(agent) = agent.text() else {
            continue;
        };
        if config.require(&agent).is_err() {
            return Err(AppError::InfrastructureAgentUnknown { function, agent });
        }
    }
    Ok(())
}

/// One config layer read through tidemark (stamp, upcast in memory): none
/// for a file with no keys, which is said.
pub(crate) fn read_layer(
    layer: &LayerText,
    notices: &mut Vec<Notice>,
) -> Result<Option<Tree>, AppError> {
    let path = layer.path.clone();
    match read::read(&layer.text) {
        Ok(Some(read)) => Ok(Some(read.tree)),
        Ok(None) => {
            notices.push(Notice::ConfigKeyless { path });
            Ok(None)
        }
        Err(ConfigError::Syntax { cause }) => Err(AppError::ConfigUnparsable {
            path,
            cause: Box::new(cause),
        }),
        // D15, owner override of Go (which warned and read on): a layer of
        // another generation is refused.
        Err(ConfigError::TooNew { found, current }) => Err(AppError::ConfigNewer {
            path,
            found,
            current,
        }),
        Err(ConfigError::TooOld { found, oldest }) => Err(AppError::ConfigOlder {
            path,
            found,
            oldest,
        }),
        Err(ConfigError::BadStamp { .. }) => Err(AppError::ConfigVersionUnreadable { path }),
        Err(other) => Err(AppError::cause(other)),
    }
}

/// A layer's violations of the schema. Under `--degraded` the run goes on
/// past them, so each is said as a warning; otherwise the refusal names each
/// one, and a warning beside it would say it twice.
fn found_in(
    layer: &LayerText,
    value: &Tree,
    home_only: Vec<Violation>,
    degraded: bool,
    notices: &mut Vec<Notice>,
) -> Vec<Violation> {
    let mut found = schema::validate(value);
    found.extend(home_only);
    if !degraded {
        return found;
    }
    for violation in &found {
        notices.push(Notice::Finding {
            text: violation.text(&layer.path),
            remedy: remedy_of(violation).to_string(),
        });
    }
    found
}

fn remedy_of(violation: &Violation) -> &'static str {
    match violation {
        Violation::UnknownKey { .. } => {
            "remove or rename the key in config.yaml (ctxloom config edit)"
        }
        _ => "give the key a value the schema accepts, or remove it (ctxloom config edit)",
    }
}

fn refused(violations: &[(Violation, String)]) -> AppError {
    let lines: String = violations
        .iter()
        .map(|(_, text)| format!("\n  - [config] {text}"))
        .collect();
    if violations
        .first()
        .is_some_and(|(violation, _)| matches!(violation, Violation::UnknownKey { .. }))
    {
        AppError::ConfigUnknownKey { violations: lines }
    } else {
        AppError::ConfigBreaksSchema { violations: lines }
    }
}

/// `--degraded`: a key the schema does not know is dropped.
fn drop_unknown_keys(value: &mut Tree, found: &[Violation]) {
    for violation in found {
        if let Violation::UnknownKey { path, .. } = violation {
            let keys: Vec<&str> = path.split('.').collect();
            remove_at(value, &keys);
        }
    }
}

fn remove_at(value: &mut Tree, keys: &[&str]) {
    match keys {
        [] => {}
        [last] => {
            value_ops::remove(value, last);
        }
        [first, rest @ ..] => {
            if let Some(child) = value_ops::entry_mut(value, first) {
                remove_at(child, rest);
            }
        }
    }
}

/// Go drops an agent that declares neither an engine nor a profile, and says so.
fn drop_engineless_agents(value: &mut Tree, path: &str, notices: &mut Vec<Notice>) {
    let Some(Tree::Map(agents)) = value_ops::entry_mut(value, "agents") else {
        return;
    };
    let binds = |body: &Tree| {
        body.entry("engine")
            .and_then(|engine| engine.entry("use"))
            .and_then(Tree::text)
            .is_some_and(|s| !s.is_empty())
            || matches!(body.entry("profiles"), Some(Tree::Seq(profiles)) if !profiles.is_empty())
    };
    let mut names: Vec<String> = agents.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    for name in names {
        let unbound = agents
            .iter()
            .find(|(n, _)| *n == name)
            .is_some_and(|(_, body)| !binds(body));
        if unbound {
            agents.retain(|(n, _)| *n != name);
            notices.push(Notice::AgentUnbound {
                agent: name.to_string(),
                path: path.to_string(),
            });
        }
    }
    if agents.is_empty() {
        value_ops::remove(value, "agents");
    }
}

/// An `agents.<name>` binding.
#[derive(Clone, Debug)]
pub struct Agent {
    pub name: String,
    /// The engine the binding names; empty is the default (`claude-code`).
    pub engine: String,
    pub model: String,
    pub effort: String,
    pub profiles: Vec<String>,
    pub runtime: String,
    pub driving: String,
    pub env: Vec<String>,
    /// `session` | `host` as the binding says it (owner ruling of
    /// 2026-11-13); empty, unsaid.
    pub session_home: String,
    /// What the agent is for, in its own words; empty, unsaid.
    pub description: String,
    /// The per-engine blocks (`agents.<n>.engine.<engine>`, ruling 57).
    pub engines: Value,
}

fn text_at(value: &Value, key: &str) -> String {
    value.entry(key).and_then(Value::text).unwrap_or_default()
}

fn list_at(value: &Value, key: &str) -> Vec<String> {
    match value.entry(key) {
        Some(Value::Seq(items)) => items.iter().filter_map(Value::text).collect(),
        _ => Vec::new(),
    }
}

/// The variables an `env` mapping gives the engine, in the order written.
fn env_variables(value: &Value) -> Vec<String> {
    match value.entry("env") {
        Some(Value::Map(entries)) => entries
            .iter()
            .map(|(variable, _)| variable.clone())
            .collect(),
        _ => Vec::new(),
    }
}

impl Config {
    /// The text at a dotted path of the evaluated configuration (defaults
    /// included), empty where no layer says one.
    pub fn text(&self, path: &str) -> String {
        Path::parse(path)
            .ok()
            .and_then(|at| self.evaluated.value_at(&at))
            .and_then(|value| value.text())
            .unwrap_or_default()
    }

    /// The agent bindings, by name, as the layers say them (a default is no
    /// part of a binding).
    pub fn agents(&self) -> Vec<Agent> {
        let Some(Value::Map(agents)) = self.evaluated.said_at(&path!("agents")) else {
            return Vec::new();
        };
        let mut out: Vec<Agent> = agents
            .iter()
            .map(|(name, body)| Agent::of(name, body))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// The agent named `name`.
    pub fn agent(&self, name: &str) -> Option<Agent> {
        self.agents().into_iter().find(|a| a.name == name)
    }

    /// The agent named for `function`; none where the config names none, and
    /// the function is then off.
    pub fn infrastructure(&self, function: Function) -> Option<String> {
        let key = function.key();
        self.evaluated
            .said_at(&path!("infrastructure.{key}"))?
            .text()
    }

    pub fn default_agent(&self) -> String {
        self.text("default_agent")
    }

    /// The profiles of the default agent: what a bare run binds.
    pub fn default_agent_profiles(&self) -> Vec<String> {
        self.agent(&self.default_agent())
            .map(|a| a.profiles)
            .unwrap_or_default()
    }

    /// Whether distilled forms are preferred: `config.content_form` is
    /// `distilled` unless it says `original` (owner ruling 59).
    pub fn prefers_distilled(&self) -> bool {
        self.text("config.content_form") != "original"
    }

    /// When a premised fragment loads: `config.premised` is `on-demand`
    /// unless it says `always` (owner ruling of 2026-11-12).
    pub fn premised(&self) -> Premised {
        match self.text("config.premised").as_str() {
            "always" => Premised::Always,
            _ => Premised::OnDemand,
        }
    }

    /// What a run does with the dependencies at its start: `sync.on_run`,
    /// `missing` unless it says `none` (rulings 59, 60).
    pub fn sync_on_run(&self) -> OnRun {
        match self.text("sync.on_run").as_str() {
            "none" => OnRun::None,
            _ => OnRun::Missing,
        }
    }

    /// How long a drain waits for what the daemon hosts (owner,
    /// 2026-11-15): `daemon.drain_timeout`, a span or `now`; none when it
    /// is not said (or, read with `--degraded`, does not read).
    pub fn drain_timeout(&self) -> Option<std::time::Duration> {
        duration_text::parse(&self.text("daemon.drain_timeout")).ok()
    }

    /// Whether the supervisor runs the broker (a pinned nats-server) beside
    /// the daemon server: `daemon.broker`, `on` or `off`, `off` unless it
    /// says `on` (owner, 2026-12-10).
    pub fn broker_on(&self) -> bool {
        self.text("daemon.broker") == "on"
    }

    /// What the home config says of the scopes, as written, empty where it
    /// says nothing: `daemon.scope`, `daemon.engine_memory_max` and
    /// `daemon.engine_swap_max`, in that order.
    pub fn scope_words(&self) -> [String; 3] {
        [
            self.text("daemon.scope"),
            self.text("daemon.engine_memory_max"),
            self.text("daemon.engine_swap_max"),
        ]
    }

    /// Where a session's outputs go, as written: `output.dir`, else
    /// [`OUTPUT_DIR_DEFAULT`] (rulings 89, 106). Relative to the project
    /// root unless absolute; the caller knows the root.
    pub fn output_dir(&self) -> String {
        let dir = self.text("output.dir");
        if dir.is_empty() {
            OUTPUT_DIR_DEFAULT.to_string()
        } else {
            dir
        }
    }

    /// Whether ctxloom manages the HUD statusline: `config.statusline` is
    /// `ctxloom` unless it says `none` (ruling 59).
    pub fn statusline(&self) -> bool {
        self.text("config.statusline") != "none"
    }

    /// The engines the project's agents are bound to, each once; claude-code,
    /// the default, when there is no agent.
    pub fn configured_engines(&self) -> Vec<String> {
        library::config::engines::engines_in_use(&self.evaluated)
    }

    /// The registered companions, by name, each with its state (OD-9, OD-10:
    /// a registration is a name; its program is found where it is asked).
    pub fn companions(&self) -> Vec<RegisteredCompanion> {
        let Some(Value::Map(registered)) = self.evaluated.said_at(&path!("companions")) else {
            return Vec::new();
        };
        let mut all: Vec<RegisteredCompanion> = registered
            .iter()
            .map(|(name, body)| RegisteredCompanion {
                name: name.clone(),
                state: CompanionState::of(&text_at(body, "state")),
            })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }
}

impl Agent {
    /// The binding `name` as its mapping declares it: its `engine` is
    /// `{ use: ENGINE, ENGINE: { model, effort, permissions } }`.
    pub fn of(name: &str, body: &Value) -> Agent {
        let selector = body.entry("engine");
        let engine = selector.map(|e| text_at(e, "use")).unwrap_or_default();
        let runs_on = if engine.is_empty() {
            library::config::engines::DEFAULT_ENGINE
        } else {
            engine.as_str()
        };
        let own = selector.and_then(|blocks| blocks.entry(runs_on));
        let blocks: Vec<(String, Value)> = match selector {
            Some(Value::Map(entries)) => entries
                .iter()
                .filter(|(key, _)| key != "use")
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        Agent {
            name: name.to_string(),
            model: own.map(|b| text_at(b, "model")).unwrap_or_default(),
            effort: own.map(|b| text_at(b, "effort")).unwrap_or_default(),
            engine,
            profiles: list_at(body, "profiles"),
            runtime: body
                .entry("runtime")
                .map(|r| text_at(r, "use"))
                .unwrap_or_default(),
            engines: Value::Map(blocks),
            driving: text_at(body, "driving"),
            env: env_variables(body),
            session_home: text_at(body, "session_home"),
            description: text_at(body, "description"),
        }
    }

    /// The binding as the listing shows it, in the config's shape (owner
    /// ruling 67): each engine's block under `engines`, as the binding holds
    /// it (an engine's permissions document as written, rulings 135-139).
    pub fn row(&self) -> AgentRow {
        // Sorted by engine, as the config writer writes them.
        let mut blocks: Vec<&(String, Value)> = match &self.engines {
            Value::Map(blocks) => blocks.iter().collect(),
            _ => Vec::new(),
        };
        blocks.sort_by(|a, b| a.0.cmp(&b.0));
        let engine_lines = blocks
            .iter()
            .map(|(engine, block)| crate::EngineLine {
                engine: engine.clone(),
                line: format!("engine.{engine}: {}", crate::json::flow(block)),
                permissions: block.entry("permissions").is_some(),
            })
            .collect();
        AgentRow {
            name: self.name.clone(),
            engine: self.engine.clone(),
            profiles: self.profiles.clone(),
            runtime: self.runtime.clone(),
            driving: self.driving.clone(),
            env: self.env.clone(),
            session_home: self.session_home.clone(),
            description: self.description.clone(),
            engines: crate::json::permissions(&self.engines),
            engine_lines,
        }
    }
}

/// An MCP server of a bundle, as a row.
pub fn mcp_row(name: &str, server: &library::model::McpServer, source: &str) -> McpRow {
    McpRow {
        name: name.to_string(),
        command: server.command.clone(),
        args: server.args.clone(),
        env: server.env.clone(),
        url: server.url.clone(),
        served_by: server.served_by.clone(),
        source: source.to_string(),
        notes: server.notes.clone(),
        installation: server.installation.clone(),
    }
}

/// The configuration as the model reads it fails to decode where a value
/// holds the wrong shape: it is then the defaults alone.
fn reduced_when_unreadable(
    evaluated: Evaluated,
    shape_failure: bool,
    declared: &Declared,
) -> Result<Evaluated, AppError> {
    let overridden_shape = schema::validate(&evaluated.said_tree()?)
        .iter()
        .any(Violation::is_shape);
    if shape_failure || overridden_shape {
        return Evaluated::new(Vec::new(), declared).map_err(AppError::cause);
    }
    Ok(evaluated)
}

/// A companion as the configuration registers it: its name and its state.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RegisteredCompanion {
    /// The name it is registered under.
    pub name: String,
    /// Whether it contributes.
    pub state: CompanionState,
}

impl RegisteredCompanion {
    /// The program its name stands for (`library::companion::program`).
    pub fn program(&self) -> String {
        library::companion::program(&self.name)
    }
}

#[cfg(test)]
#[path = "config.test.rs"]
mod tests;
