//! The layered configuration, loaded: the layers read, judged against the
//! schema, merged, overridden and given the shipped engine registry; and the
//! typed reading of what it says.

use angzarr_yaml::Value;
use ctxloom_ports::{ConfigFiles, LayerText, Scope, Source};
use library::compose::Premised;
use library::config::engines;
use library::config::layer::{self, Note};
use library::config::overrides;
use library::config::schema::{self, Violation};
use library::config::CURRENT;
use library::ConfigError;

use crate::error::{AppError, Notice};
use crate::views::{AgentRow, McpRow};
use library::companion::State as CompanionState;

/// The flags and variables that bear on the configuration.
#[derive(Clone, Debug, Default)]
pub struct Flags {
    /// `--degraded` (or `CTXLOOM_DEGRADED=1`).
    pub degraded: bool,
    /// Every `--config-set <path>=<value>`.
    pub config_set: Vec<String>,
    /// `--no-companions`.
    pub no_companions: bool,
    /// Whether the user trusts the project (step 8 U2, ruling 142): the
    /// daemon's verdict, from its trust index, for a launch it makes and
    /// every library read it serves (step 10a U7, D7). Only
    /// then does the project layer's own project-only settings (ruling 46's
    /// keys) apply; otherwise they are held back, said, and named in
    /// [`Config::held_back`]. Never the client's to say: no flag or variable
    /// sets it, and every in-process verb holds them back (until T13).
    pub trusted: bool,
}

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

/// Whether Go ctxloom still runs on this machine (`legacy.go`, owner ruling
/// 162), beside this one: doctor leaves its Go-era hooks alone until it is
/// retired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyGo {
    /// Go ctxloom is installed (the default): its hooks are live.
    Present,
    /// Go ctxloom is gone: its hooks are stale.
    Retired,
}

/// The configuration, read.
#[derive(Clone, Debug)]
pub struct Config {
    pub value: Value,
    /// What the layers set, home and project merged (`config show --raw`):
    /// no override of the environment's or the flags', nothing filled in.
    pub raw: Value,
    pub source: Source,
    /// The project-only settings the project layer said and an untrusted
    /// project holds back (ruling 46's keys): their dotted paths, in the
    /// order they were found. Empty for a trusted project.
    pub held_back: Vec<String>,
}

/// Load the configuration: the layers, the environment's overrides, the
/// flags' overrides, and the shipped registry under what they leave.
pub fn load(
    files: &dyn ConfigFiles,
    environ: &[(String, String)],
    flags: &Flags,
    notices: &mut Vec<Notice>,
) -> Result<Config, AppError> {
    if let Some(root) = files.ignored_root() {
        notices.push(Notice::RootIgnored { root });
    }
    let layers = files.layers().map_err(AppError::Cause)?;
    let project_path = files.project_layer_path();
    let mut violations: Vec<String> = Vec::new();
    let mut shape_failure = false;
    let mut values = Vec::new();
    let mut held_back = Vec::new();
    for layer in &layers {
        let mut value = read_layer(layer, notices)?;
        // A literal that looks like a secret in an `env` entry: refused in the
        // project's config (it is committed), said of the home's. Judged
        // before anything is held back, so trusting changes nothing here.
        let mut secrets = Vec::new();
        for path in schema::secret_literals(&value) {
            if project_path.as_deref() == Some(layer.path.as_str()) {
                secrets.push(Violation::Breaks {
                    path,
                    detail: "holds a literal that looks like a secret; keep the secret in your environment and name it with a reference such as ${env:NAME}".to_string(),
                });
            } else {
                notices.push(Notice::EnvSecretLiteral {
                    path,
                    file: layer.path.clone(),
                });
            }
        }
        if project_path.as_deref() == Some(layer.path.as_str()) && !flags.trusted {
            // Step 10a U7 (D7): held back until the user trusts the
            // project, and said by its typed notice.
            for (key, _) in engines::strip_project_only(&mut value) {
                held_back.push(key.clone());
                notices.push(Notice::UntrustedSetting {
                    path: key,
                    file: layer.path.clone(),
                    home_file: files.layer_path(Scope::Home),
                });
            }
        }
        let mut home_only = Vec::new();
        if project_path.as_deref() == Some(layer.path.as_str()) {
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
        home_only.extend(secrets);
        let found = judged(layer, &value, home_only, flags.degraded, notices);
        shape_failure |= found.iter().any(Violation::is_shape);
        if flags.degraded {
            drop_unknown_keys(&mut value, &found);
        }
        violations.extend(found.into_iter().map(|v| v.text(&layer.path)));
        drop_engineless_agents(&mut value, &layer.path, notices);
        values.push(value);
    }
    if !violations.is_empty() && !flags.degraded {
        return Err(refused(&violations));
    }
    let merged = layer::merge_layers(&values);
    // `--raw` (GetConfig's SET): what the layers set, home and project
    // merged, before any override or stamp (owner ruling 2026-11-17).
    let raw = merged.clone();
    let merged = override_with(merged, environ, flags, notices)?;
    let mut merged = reduced_when_unreadable(merged, shape_failure);
    stamp(&mut merged);
    if !shape_failure {
        check_infrastructure(&merged)?;
    }
    Ok(Config {
        value: merged,
        raw,
        source: files.source(),
        held_back,
    })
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
fn check_infrastructure(merged: &Value) -> Result<(), AppError> {
    let Some(Value::Map(named)) = merged.get("infrastructure") else {
        return Ok(());
    };
    for (function, agent) in named {
        let Some(agent) = agent.as_str() else {
            continue;
        };
        if merged.get("agents").and_then(|a| a.get(agent)).is_none() {
            return Err(AppError::InfrastructureAgentUnknown {
                function: function.clone(),
                agent: agent.to_string(),
            });
        }
    }
    Ok(())
}

/// The path of the project's own config file, when there is a project and it
/// is a file apart from the home's.
pub(crate) fn read_layer(layer: &LayerText, notices: &mut Vec<Notice>) -> Result<Value, AppError> {
    let read = layer::read(&layer.text).map_err(|e| match e {
        ConfigError::Syntax { cause } => AppError::ConfigUnparsable {
            path: layer.path.clone(),
            cause: Box::new(cause),
        },
        other => AppError::cause(other),
    })?;
    let path = layer.path.clone();
    for note in read.notes {
        match note {
            // D15, owner override of Go (which warned and read on): a layer
            // of another generation is refused.
            Note::Newer { found, current } => {
                return Err(AppError::ConfigNewer {
                    path,
                    found,
                    current,
                })
            }
            Note::Older { found, oldest } => {
                return Err(AppError::ConfigOlder {
                    path,
                    found,
                    oldest,
                })
            }
            Note::NotInteger => return Err(AppError::ConfigVersionUnreadable { path }),
            Note::Keyless => notices.push(Notice::ConfigKeyless { path: path.clone() }),
        }
    }
    Ok(read.value)
}

/// A layer's violations of the schema. Under `--degraded` the run goes on
/// past them, so each is said as a warning; otherwise the refusal names each
/// one, and a warning beside it would say it twice.
fn judged(
    layer: &LayerText,
    value: &Value,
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

fn refused(violations: &[String]) -> AppError {
    let lines: String = violations
        .iter()
        .map(|v| format!("\n  - [config] {v}"))
        .collect();
    if violations
        .first()
        .is_some_and(|v| v.starts_with("unknown key"))
    {
        AppError::ConfigUnknownKey { violations: lines }
    } else {
        AppError::ConfigBreaksSchema { violations: lines }
    }
}

/// `--degraded`: a key the schema does not know is dropped.
fn drop_unknown_keys(value: &mut Value, found: &[Violation]) {
    for violation in found {
        if let Violation::UnknownKey { path, .. } = violation {
            let keys: Vec<&str> = path.split('.').collect();
            remove_at(value, &keys);
        }
    }
}

fn remove_at(value: &mut Value, keys: &[&str]) {
    match keys {
        [] => {}
        [last] => {
            value.remove(last);
        }
        [first, rest @ ..] => {
            if let Some(child) = value.get_mut(first) {
                remove_at(child, rest);
            }
        }
    }
}

/// Go drops an agent that declares neither an engine nor a profile, and says so.
fn drop_engineless_agents(value: &mut Value, path: &str, notices: &mut Vec<Notice>) {
    let Some(Value::Map(agents)) = value.get_mut("agents") else {
        return;
    };
    let mut names: Vec<String> = agents.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    for name in names {
        let body = agents.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
        let binds = body.is_some_and(|body| {
            body.get("engine")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
                || body
                    .get("profiles")
                    .and_then(Value::as_seq)
                    .is_some_and(|p| !p.is_empty())
        });
        if !binds {
            agents.retain(|(n, _)| *n != name);
            notices.push(Notice::text(format!(
                "agents.{name} in {path} declares neither an engine nor profiles, so nothing could resolve an engine for it — an agent bound to nothing is not an agent; the entry is ignored"
            )));
        }
    }
    if agents.is_empty() {
        value.remove("agents");
    }
}

/// What a `--config-set` is named as where a file would be.
const CONFIG_SET: &str = "--config-set";

/// The environment's and the flags' overrides laid over `merged`. A
/// `--config-set` the schema refuses (an unknown key, a value it does not
/// allow) is refused as a layer saying it is, named `--config-set`, unless
/// `--degraded`; the environment's are said and set anyway (Go's overlay).
fn override_with(
    merged: Value,
    environ: &[(String, String)],
    flags: &Flags,
    notices: &mut Vec<Notice>,
) -> Result<Value, AppError> {
    let (found, problems) = overrides::read(environ, &flags.config_set);
    for problem in problems {
        notices.push(Notice::text(format!(
            "config override resolution: {problem}"
        )));
    }
    if found.env.is_empty() && found.flags.is_empty() {
        return Ok(merged);
    }
    let known = |path: &[String]| schema::known_path(path);
    let validate = |path: &[String], value: &Value| schema::validate_at(path, value);
    let env_only = overrides::Overrides {
        env: found.env,
        flags: Vec::new(),
    };
    let from_env = overrides::apply(&merged, &env_only, &known, &validate);
    say_applied(&from_env, notices);
    let flags_only = overrides::Overrides {
        env: Vec::new(),
        flags: found.flags,
    };
    let from_flags = overrides::apply(&from_env.value, &flags_only, &known, &validate);
    if !flags.degraded {
        // What the flags added to what the schema refuses is theirs.
        let before = schema::validate(&from_env.value);
        let added: Vec<Violation> = schema::validate(&from_flags.value)
            .into_iter()
            .filter(|violation| !before.contains(violation))
            .collect();
        if !added.is_empty() {
            // The refusal names each one; a warning beside it would say it
            // twice (as `judged` does not, for a layer).
            let texts: Vec<String> = added.iter().map(|v| v.text(CONFIG_SET)).collect();
            return Err(refused(&texts));
        }
    }
    say_applied(&from_flags, notices);
    Ok(from_flags.value)
}

/// The problems and warnings of applying overrides, said.
fn say_applied(applied: &overrides::Applied, notices: &mut Vec<Notice>) {
    for error in &applied.errors {
        notices.push(Notice::text(format!("config override resolution: {error}")));
    }
    for warning in &applied.warnings {
        notices.push(Notice::text(warning.clone()));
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
    /// The per-engine blocks (`agents.<n>.engines`, ruling 57).
    pub engines: Value,
}

fn text_at(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn list_at(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_seq)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The variables an `env` mapping gives the engine, in the order written.
fn env_variables(value: &Value) -> Vec<String> {
    value
        .get("env")
        .and_then(Value::as_map)
        .map(|entries| {
            entries
                .iter()
                .map(|(variable, _)| variable.clone())
                .collect()
        })
        .unwrap_or_default()
}

impl Config {
    /// The text at a dotted path, empty where there is none.
    pub fn text(&self, path: &str) -> String {
        let mut here = Some(&self.value);
        for key in path.split('.') {
            here = here.and_then(|v| v.get(key));
        }
        here.and_then(Value::as_str).unwrap_or_default().to_string()
    }

    /// The agent bindings, by name.
    pub fn agents(&self) -> Vec<Agent> {
        let Some(Value::Map(agents)) = self.value.get("agents") else {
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
        let name = self
            .value
            .get("infrastructure")
            .and_then(|i| i.get(function.key()))
            .and_then(Value::as_str)?;
        Some(name.to_string())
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

    /// Whether Go ctxloom still runs on this machine: `legacy.go` is
    /// `present` unless it says `retired` (owner ruling 162).
    pub fn legacy_go(&self) -> LegacyGo {
        match self.text("legacy.go").as_str() {
            "retired" => LegacyGo::Retired,
            _ => LegacyGo::Present,
        }
    }

    /// How long a drain waits for what the daemon hosts (owner,
    /// 2026-11-15): `daemon.drain_timeout`, a span or `now`; none when it
    /// is not said (or, read with `--degraded`, does not read).
    pub fn drain_timeout(&self) -> Option<std::time::Duration> {
        duration_text::parse(&self.text("daemon.drain_timeout")).ok()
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
        library::config::engines::engines_in_use(&self.value)
    }

    /// The registered companions, by name, each with its state (OD-9, OD-10:
    /// a registration is a name; its program is found where it is asked).
    pub fn companions(&self) -> Vec<RegisteredCompanion> {
        let Some(Value::Map(registered)) = self.value.get("companions") else {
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
    /// The binding `name` as its mapping declares it.
    pub fn of(name: &str, body: &Value) -> Agent {
        let engine = text_at(body, "engine");
        let runs_on = if engine.is_empty() {
            library::config::engines::DEFAULT_ENGINE
        } else {
            engine.as_str()
        };
        let own = body.get("engines").and_then(|blocks| blocks.get(runs_on));
        Agent {
            name: name.to_string(),
            model: own.map(|b| text_at(b, "model")).unwrap_or_default(),
            effort: own.map(|b| text_at(b, "effort")).unwrap_or_default(),
            engine,
            profiles: list_at(body, "profiles"),
            runtime: text_at(body, "runtime"),
            engines: match body.get("engines") {
                Some(blocks @ Value::Map(_)) => blocks.clone(),
                _ => Value::Map(Vec::new()),
            },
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
                line: format!("engines.{engine}: {}", crate::json::flow(block)),
                permissions: block.get("permissions").is_some(),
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
fn reduced_when_unreadable(merged: Value, shape_failure: bool) -> Value {
    let overridden_shape = schema::validate(&merged).iter().any(Violation::is_shape);
    if shape_failure || overridden_shape {
        return Value::Map(Vec::new());
    }
    merged
}

/// The document says the generation this build writes.
fn stamp(value: &mut Value) {
    if !matches!(value, Value::Map(_)) {
        *value = Value::Map(Vec::new());
    }
    *value.entry("schema_version") = Value::Scalar(CURRENT.to_string());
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
