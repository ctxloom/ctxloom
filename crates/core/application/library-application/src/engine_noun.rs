//! `engine list|show <engine>`: the read-only noun of the programs ctxloom
//! drives, each with the settings its agents will use and the layer that said
//! each.

/// The engines a person is told of: the declared set, in name order, the
/// test engines (`mock-*`) left out of a build without `test-support`.
pub(crate) fn listed(declared: &Declared) -> Vec<String> {
    let mut names: Vec<String> = declared
        .names()
        .into_iter()
        .filter(|engine| shown(engine))
        .map(ToString::to_string)
        .collect();
    names.sort();
    names
}

/// Whether a person is told of `engine`: every one, but a test engine
/// (`mock-*`) in a build without `test-support`.
#[cfg(not(feature = "test-support"))]
fn shown(engine: &str) -> bool {
    !engine.starts_with("mock-")
}

/// Under `test-support` every declared engine is shown, the test engines too.
#[cfg(feature = "test-support")]
// Compiled only under `test-support`, which this crate's own tests do not turn on.
#[cfg_attr(test, mutants::skip)]
fn shown(_engine: &str) -> bool {
    true
}

use library::config::declared::Declared;
use library::config::engines::{self, AuthSource, AuthState, Change, Effective, Override, Sourced};
use library::config::evaluated::LAYER_DEFAULT;
use serde::Serialize;

use crate::agents::engine_error;
use crate::error::AppError;
use crate::project::{Library, Outcome, Project};
use client_args::Flags;

/// A value and the layer that said it: `default`, `home`, `project`, `env`,
/// `--config-set` (a file layer by its path, trimmed to where the paths
/// diverge).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourcedValue<T> {
    pub value: T,
    pub source: String,
}

/// The runtime an agent runs in, and what its own replaced. An override is
/// never silent: `overrides` is the value that would have stood, whose layer
/// said it (`overrides_source`), and `change` how they differ (`weakens`,
/// `strengthens`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuntimeSetting {
    pub value: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrides: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrides_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<&'static str>,
}

/// What an agent runs with, each setting with the layer that said it. A model
/// or an effort nobody set is `null`: the engine's own default, no flag is
/// passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentSettings {
    pub model: SourcedValue<Option<String>>,
    pub effort: SourcedValue<Option<String>>,
    pub permissions: PermissionsSetting,
    pub runtime: RuntimeSetting,
    pub env: EnvSetting,
    /// Whose home the engine runs on (`session` | `host`): the agent's own,
    /// else its engine block's, else `session` (owner ruling of 2026-11-13).
    pub session_home: SourcedValue<String>,
    /// Whether the agent's own binding said the session home.
    #[serde(skip)]
    pub session_home_by_agent: bool,
    /// How long an ask of the engine waits for an answer, as written (a
    /// span, or `now`): the engine block's, else `5m` (OD-41, D16).
    pub approval_timeout: SourcedValue<String>,
}

/// The engine's own permissions document an agent runs with (owner rulings
/// 133-139): as written, passed to the engine verbatim and never checked;
/// `null` is none, and nothing is passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PermissionsSetting {
    pub value: Option<serde_json::Value>,
    pub source: String,
    /// The document on one line in YAML's flow form, for text; empty when
    /// there is none.
    #[serde(skip)]
    pub line: String,
}

/// The variables a launch gives the engine through templates (owner ruling
/// 66: the engine block's, merged with the agent's own key by key): the list, the highest layer that
/// said any of it, and each name with the layer that said it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvSetting {
    pub value: Vec<String>,
    pub source: String,
    pub keys: Vec<EnvKey>,
}

/// One variable of an agent's env, the layer that said it and where its
/// value comes from (`env:MY_KEY`, `ctxloom:user_home`, `literal`): names
/// alone, never a value or a literal's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvKey {
    pub name: String,
    pub source: String,
    pub from: String,
}

/// One agent bound to an engine, with its settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EngineAgent {
    pub name: String,
    #[serde(flatten)]
    pub settings: AgentSettings,
}

/// Where an engine's credential comes from and whether it is there: the
/// credential type in force (`auth.use`, empty where no layer selects one and
/// the engine's built-in source stands) with the variant blocks the layers
/// hold, the layer that said the type, and whether the source is satisfied.
/// A name or a path, never a value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuthSetting {
    /// `auth.use`.
    #[serde(rename = "use")]
    pub selected: String,
    /// Every `auth.<type>` block as the layers hold it (templates, never
    /// resolved).
    pub blocks: serde_json::Value,
    pub source: String,
    /// `present`, `missing` or `not-needed`.
    pub state: &'static str,
}

/// One engine: what its agents share, and what each agent of it resolves to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EngineRow {
    pub name: String,
    pub command: SourcedValue<String>,
    pub session_home: SourcedValue<String>,
    pub runtime: SourcedValue<String>,
    pub env: EnvSetting,
    pub auth: AuthSetting,
    /// How long an ask of the engine waits for an answer (OD-41, D16).
    pub approval_timeout: SourcedValue<String>,
    pub agents: Vec<EngineAgent>,
}

impl Library {
    /// `engine list`: the engines ctxloom drives.
    pub fn engine_list(&self, flags: &Flags) -> Outcome<Vec<EngineRow>> {
        self.run(flags, |p| {
            listed(p.config.evaluated.declared())
                .iter()
                .map(|engine| p.engine_row(engine))
                .collect()
        })
    }

    /// `engine show <engine>`.
    pub fn engine_show(&self, flags: &Flags, name: &str) -> Outcome<EngineRow> {
        self.run(flags, |p| {
            let known = listed(p.config.evaluated.declared());
            if !known.iter().any(|engine| engine == name) {
                return Err(AppError::UnknownEngine {
                    engine: name.to_string(),
                    known: known.join(", "),
                });
            }
            p.engine_row(name)
        })
    }
}

impl Project {
    fn engine_row(&self, engine: &str) -> Result<EngineRow, AppError> {
        let shared =
            engines::engine_settings(&self.config.evaluated, engine).map_err(engine_error)?;
        let mut agents = Vec::new();
        // An engine's agents: those bound to it, and those with a block for
        // it (they run on it under `run --engine`, ruling 57), each with the
        // values of its block for THIS engine.
        for agent in self.config.agents() {
            let bound = self.effective_of(&agent)?.engine.value == engine;
            let has_block = engines::agent_blocks(&self.config.evaluated, &agent.name)
                .iter()
                .any(|e| e == engine);
            if bound || has_block {
                let effective = engines::effective_on(&self.config.evaluated, &agent.name, engine)
                    .map_err(engine_error)?;
                agents.push(EngineAgent {
                    name: agent.name,
                    settings: settings_of(&effective),
                });
            }
        }
        Ok(EngineRow {
            name: engine.to_string(),
            command: sourced(&shared.command),
            session_home: sourced(&shared.session_home),
            runtime: sourced(&shared.runtime),
            env: env_setting(&shared),
            auth: self.auth_setting(engine, &shared),
            approval_timeout: sourced(&shared.approval_timeout),
            agents,
        })
    }

    /// Whether the source is there, by the environment the process has (and,
    /// for a file only the human's own session may share, the user's files).
    /// Never a value.
    fn auth_setting(&self, engine: &str, shared: &Effective) -> AuthSetting {
        let auth = &shared.auth;
        let exported = |name: &str| {
            self.environ
                .iter()
                .any(|(key, value)| key == name && !value.is_empty())
        };
        let file_present = |path: &str| {
            // HOME, else the USERPROFILE Windows exports in its place.
            let exported_value = |name: &str| {
                self.environ
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
            };
            let home = exported_value("HOME").or_else(|| exported_value("USERPROFILE"));
            let path = match (path.strip_prefix("~/"), home) {
                (Some(rest), Some(home)) => format!("{home}/{rest}"),
                _ => path.to_string(),
            };
            self.ports
                .as_ref()
                .is_some_and(|ports| ports.user.exists(&path).unwrap_or(false))
        };
        // The built-in source of an engine whose keys are optional (opencode,
        // rulings 69 and 79) needs none: a run on none is keyless.
        let optional = auth.is_default() && !AuthSource::required(engine);
        let state = match auth.value.status(true, &exported, &file_present) {
            AuthState::NotNeeded => "not-needed",
            AuthState::Present { .. } => "present",
            AuthState::Missing if optional => "not-needed",
            AuthState::Missing => "missing",
        };
        AuthSetting {
            selected: shared
                .auth_use
                .as_ref()
                .map(|said| said.value.clone())
                .unwrap_or_default(),
            blocks: self.auth_blocks(engine),
            source: auth.layer.clone(),
            state,
        }
    }

    /// The `auth.<type>` blocks `engines.<engine>.auth` holds, as the layers
    /// merged them.
    fn auth_blocks(&self, engine: &str) -> serde_json::Value {
        let at = ply::path!("engines.{engine}.auth");
        match self.config.evaluated.value_at(&at) {
            Some(tidemark_files::Value::Map(entries)) => serde_json::Value::Object(
                entries
                    .into_iter()
                    .filter(|(kind, _)| kind != "use")
                    .map(|(kind, block)| (kind, crate::json::document(&block)))
                    .collect(),
            ),
            _ => serde_json::Value::Object(serde_json::Map::new()),
        }
    }
}

fn sourced<T: Clone>(from: &Sourced<T>) -> SourcedValue<T> {
    SourcedValue {
        value: from.value.clone(),
        source: from.layer.clone(),
    }
}

/// What the agent runs with, as `agent show` and `engine show` print it.
pub(crate) fn settings_of(effective: &Effective) -> AgentSettings {
    let optional = |setting: &Option<Sourced<String>>| match setting {
        Some(set) => SourcedValue {
            value: Some(set.value.clone()),
            source: set.layer.clone(),
        },
        None => SourcedValue {
            value: None,
            source: LAYER_DEFAULT.to_string(),
        },
    };
    let mut runtime = RuntimeSetting {
        value: effective.runtime.value.clone(),
        source: effective.runtime.layer.clone(),
        overrides: None,
        overrides_source: None,
        change: None,
    };
    if let Override::Replaced {
        replaced, change, ..
    } = &effective.runtime_override
    {
        runtime.overrides = Some(replaced.value.clone());
        runtime.overrides_source = Some(replaced.layer.clone());
        runtime.change = Some(change_word(*change));
    }
    AgentSettings {
        model: optional(&effective.model),
        effort: optional(&effective.effort),
        permissions: match &effective.permissions {
            Some(document) => PermissionsSetting {
                value: Some(crate::json::document(&document.value)),
                source: document.layer.clone(),
                line: crate::json::flow(&document.value),
            },
            None => PermissionsSetting {
                value: None,
                source: LAYER_DEFAULT.to_string(),
                line: String::new(),
            },
        },
        runtime,
        env: env_setting(effective),
        session_home: sourced(&effective.session_home),
        session_home_by_agent: effective.session_home_by_agent,
        approval_timeout: sourced(&effective.approval_timeout),
    }
}

/// The engine environment `effective` gives an engine: its variables, the
/// layer that said them and, for each, where its value comes from (names
/// alone, never a value or a literal's text).
fn env_setting(effective: &Effective) -> EnvSetting {
    EnvSetting {
        value: effective.env.value.clone(),
        source: effective.env.layer.clone(),
        keys: effective
            .env_keys
            .iter()
            .zip(&effective.env_entries)
            .map(|(key, entry)| EnvKey {
                name: key.value.clone(),
                source: key.layer.clone(),
                from: entry.template.from(),
            })
            .collect(),
    }
}

/// The word the JSON carries for how a runtime differs from the one it
/// replaced.
pub(crate) fn change_word(change: Change) -> &'static str {
    match change {
        Change::Weakens => "weakens",
        Change::Strengthens => "strengthens",
    }
}

#[cfg(test)]
#[path = "engine_noun.test.rs"]
mod tests;
