//! What sizes the scopes or turns them off: the home config's
//! (`daemon.scope`, `daemon.engine_memory_max`, `daemon.engine_swap_max`) and
//! the environment's (`CTXLOOM_DAEMON_SCOPE`, `CTXLOOM_ENGINE_MEMORY_MAX`,
//! `CTXLOOM_ENGINE_SWAP_MAX`), the environment's winning.
//!
//! A size is systemd's own (`8G`, `512M`, digits and one of `KMGTPE`), or
//! `none`: no cap (memory), no limit on swap.

use coded_diagnostic::{code, Arg, Diagnostic};
use process_env::EnvSnapshot;

/// The environment variable that overrides `daemon.scope`; `off` turns the
/// daemon's own scope off, `on` back on.
pub const DAEMON_SCOPE_VARIABLE: &str = "CTXLOOM_DAEMON_SCOPE";
/// The environment variable that overrides `daemon.engine_memory_max`.
pub const ENGINE_MEMORY_MAX_VARIABLE: &str = "CTXLOOM_ENGINE_MEMORY_MAX";
/// The environment variable that overrides `daemon.engine_swap_max`.
pub const ENGINE_SWAP_MAX_VARIABLE: &str = "CTXLOOM_ENGINE_SWAP_MAX";

/// What an engine's scope may hold of memory when nothing says.
pub const DEFAULT_MEMORY_MAX: &str = "8G";
/// What an engine's scope may hold of swap when nothing says.
pub const DEFAULT_SWAP_MAX: &str = "1G";
/// The word that turns a cap off.
pub const NONE: &str = "none";

/// The home config's words for the three settings, empty where it says none.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConfigSays<'a> {
    pub scope: &'a str,
    pub memory_max: &'a str,
    pub swap_max: &'a str,
}

/// The settings in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether the daemon is started in a scope of its own.
    pub daemon_scope: bool,
    /// An engine's memory cap, a systemd size; none, no cap (and no scope).
    pub memory_max: Option<String>,
    /// An engine's swap cap, a systemd size; `infinity` when `none` was said.
    pub swap_max: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            daemon_scope: true,
            memory_max: Some(DEFAULT_MEMORY_MAX.to_string()),
            swap_max: DEFAULT_SWAP_MAX.to_string(),
        }
    }
}

/// A setting that is not one: its source, and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadSetting {
    /// The variable or the config key.
    pub source: String,
    pub value: String,
    pub wanted: &'static str,
}

impl std::fmt::Display for BadSetting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for BadSetting {
    fn code(&self) -> &str {
        code!("bad-setting")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("source", self.source.as_str().into()),
            ("value", self.value.as_str().into()),
            ("wanted", self.wanted.into()),
        ]
    }
}

const WANTED_SIZE: &str = "a size such as 8G or 512M, or none";
const WANTED_SWITCH: &str = "on or off";

impl Settings {
    /// The settings `config` and `env` say: the environment's word where it
    /// has one, else the config's, else the default. The first setting that
    /// is not one is the error.
    pub fn resolve(config: &ConfigSays<'_>, env: &EnvSnapshot) -> Result<Settings, BadSetting> {
        let say = |variable: &str, from_config: &str| -> String {
            env.utf8(variable)
                .filter(|word| !word.is_empty())
                .map_or_else(|| from_config.to_string(), str::to_string)
        };
        let source = |variable: &str, key: &str| -> String {
            match env.utf8(variable).filter(|word| !word.is_empty()) {
                Some(_) => variable.to_string(),
                None => key.to_string(),
            }
        };
        let scope = say(DAEMON_SCOPE_VARIABLE, config.scope);
        let memory = say(ENGINE_MEMORY_MAX_VARIABLE, config.memory_max);
        let swap = say(ENGINE_SWAP_MAX_VARIABLE, config.swap_max);
        let bad = |variable, key, word: &str, wanted| BadSetting {
            source: source(variable, key),
            value: word.to_string(),
            wanted,
        };
        let daemon_scope = match scope.as_str() {
            "" | "on" => true,
            "off" => false,
            other => {
                return Err(bad(
                    DAEMON_SCOPE_VARIABLE,
                    "daemon.scope",
                    other,
                    WANTED_SWITCH,
                ))
            }
        };
        let memory_max = match memory.as_str() {
            "" => Some(DEFAULT_MEMORY_MAX.to_string()),
            NONE => None,
            word if is_size(word) => Some(word.to_string()),
            other => {
                return Err(bad(
                    ENGINE_MEMORY_MAX_VARIABLE,
                    "daemon.engine_memory_max",
                    other,
                    WANTED_SIZE,
                ))
            }
        };
        let swap_max = match swap.as_str() {
            "" => DEFAULT_SWAP_MAX.to_string(),
            NONE => "infinity".to_string(),
            word if is_size(word) => word.to_string(),
            other => {
                return Err(bad(
                    ENGINE_SWAP_MAX_VARIABLE,
                    "daemon.engine_swap_max",
                    other,
                    WANTED_SIZE,
                ))
            }
        };
        Ok(Settings {
            daemon_scope,
            memory_max,
            swap_max,
        })
    }

    /// [`Settings::resolve`], or the defaults beside the setting that was
    /// none: a bad word never silently drops a cap.
    pub fn resolve_or_default(
        config: &ConfigSays<'_>,
        env: &EnvSnapshot,
    ) -> (Settings, Option<BadSetting>) {
        match Settings::resolve(config, env) {
            Ok(settings) => (settings, None),
            Err(bad) => (Settings::default(), Some(bad)),
        }
    }

    /// The environment that hands these settings to a process that reads
    /// only the environment (a runner): the variables above.
    pub fn env_pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            (
                DAEMON_SCOPE_VARIABLE,
                if self.daemon_scope { "on" } else { "off" }.to_string(),
            ),
            (
                ENGINE_MEMORY_MAX_VARIABLE,
                self.memory_max.clone().unwrap_or_else(|| NONE.to_string()),
            ),
            (
                ENGINE_SWAP_MAX_VARIABLE,
                if self.swap_max == "infinity" {
                    NONE.to_string()
                } else {
                    self.swap_max.clone()
                },
            ),
        ]
    }
}

/// Whether `word` is a systemd size: digits, then at most one of `KMGTPE`.
pub fn is_size(word: &str) -> bool {
    let digits = word.trim_end_matches(|c: char| "KMGTPE".contains(c));
    let suffix = word.len() - digits.len();
    suffix <= 1 && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
#[path = "settings.test.rs"]
mod tests;
