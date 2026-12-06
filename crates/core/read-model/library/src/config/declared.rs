//! The variant sets an engine adapter declares, judged against a config tree.
//! Open over closed: the config reader holds no list of engines; the
//! composition hands it what the adapters declare ([`Declared`], the domain
//! crate `declared-engines`), and a `use:` naming anything else is refused
//! with a code.

use tidemark_files::Value;

pub use declared_engines::{Declared, DeclaredEngine};

use crate::error::ConfigError;

/// The engine an agent that names none runs on.
pub const DEFAULT_ENGINE: &str = "claude-code";

fn unknown(path: String, found: &str, known: &[&str]) -> ConfigError {
    let mut known: Vec<&str> = known.to_vec();
    known.sort_unstable();
    ConfigError::UnknownVariant {
        path,
        found: found.to_string(),
        known: known.join(", "),
    }
}

/// Judge a `{ use: X, X: {..}, Y: {..} }` mapping at `path`: its `use` and
/// every other key must be one of `known`.
fn judge_variants(path: &str, block: &Value, known: &[&str]) -> Result<(), ConfigError> {
    let Value::Map(entries) = block else {
        return Ok(());
    };
    for (key, value) in entries {
        if key == "use" {
            if let Some(chosen) = value.text() {
                if !known.contains(&chosen.as_str()) {
                    return Err(unknown(format!("{path}.use"), &chosen, known));
                }
            }
        } else if !known.contains(&key.as_str()) {
            return Err(unknown(format!("{path}.{key}"), key, known));
        }
    }
    Ok(())
}

/// The auth types an engine declares, as names.
fn auth_types<'a>(declared: &'a Declared, engine: &str) -> Option<Vec<&'a str>> {
    declared
        .engine(engine)
        .map(|e| e.auth_types.iter().map(String::as_str).collect())
}

/// Judge every `use:` of an upcast, merged tree against what is declared:
/// each key of `engines`, each agent's `engine.use` and its engine blocks,
/// each `auth.use` (of an engine block and of an agent's) and the type blocks
/// beside it. Unselected variant blocks are named by their keys and judged the
/// same way; nothing is resolved.
///
/// # Errors
/// [`ConfigError::UnknownVariant`] for the first name no adapter declares.
pub fn check_variants(tree: &Value, declared: &Declared) -> Result<(), ConfigError> {
    let names = declared.names();
    if let Some(Value::Map(engines)) = tree.entry("engines") {
        for (name, block) in engines {
            if declared.engine(name).is_none() {
                return Err(unknown("engines".to_string(), name, &names));
            }
            if let Some(types) = auth_types(declared, name) {
                if let Some(auth) = block.entry("auth") {
                    judge_variants(&format!("engines.{name}.auth"), auth, &types)?;
                }
            }
        }
    }
    if let Some(Value::Map(agents)) = tree.entry("agents") {
        for (agent, binding) in agents {
            if let Some(engine) = binding.entry("engine") {
                judge_variants(&format!("agents.{agent}.engine"), engine, &names)?;
            }
            let used = binding
                .entry("engine")
                .and_then(|engine| engine.entry("use"))
                .and_then(Value::text)
                .unwrap_or_else(|| DEFAULT_ENGINE.to_string());
            if let (Some(types), Some(auth)) = (auth_types(declared, &used), binding.entry("auth"))
            {
                judge_variants(&format!("agents.{agent}.auth"), auth, &types)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "declared.test.rs"]
mod tests;
