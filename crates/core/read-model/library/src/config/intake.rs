//! ctxloom's rules for ply's intake (`ply::intake`): which variables are
//! config, how a value is read, and what the layers of a load are. Reading
//! the files, the environment's nesting (`__`), the case match against the
//! keys below, `--config-set` and the layer names are ply's.

use std::path::PathBuf;

use ply::intake::{intake, Coerce, EnvRules, FileLayer, Intaken, Sources};
use process_env::EnvSnapshot;
use tidemark_files::Value;

use crate::config::declared::Declared;
use crate::config::schema;

/// What a variable's name starts with to be config: `CTXLOOM_CONFIG__ENGINES__
/// CLAUDE_CODE__COMMAND` is `engines.claude-code.command`.
pub const ENV_PREFIX: &str = "CTXLOOM_CONFIG__";

/// The role of the home file's layer.
pub const HOME: &str = ply::intake::HOME;
/// The role of the project file's layer.
pub const PROJECT: &str = ply::intake::PROJECT;

/// A value from the environment or a flag: the text, except where the schema
/// says the key is a list, which is split at commas. Decided per key by the
/// schema, never by what the text looks like.
#[derive(Clone, Copy, Default, Debug)]
pub struct BySchema;

impl Coerce for BySchema {
    fn coerce(&self, path: &[String], raw: &str) -> Value {
        if schema::is_list_at(path) {
            Value::Seq(
                raw.split(',')
                    .map(|item| Value::Str(item.trim().to_string()))
                    .collect(),
            )
        } else {
            Value::Str(raw.to_string())
        }
    }
}

/// The variable `name` past the prefix with each engine whose name holds a
/// hyphen spelled as a variable can spell it: `CLAUDE_CODE` is `CLAUDE-CODE`.
/// Only the engines the adapters declare are renamed, whole keys of the path.
pub fn spelled(declared: &Declared, name: &str) -> String {
    name.split(ply::intake::SEPARATOR)
        .map(|key| {
            declared
                .names()
                .into_iter()
                .find(|engine| {
                    engine.contains('-') && engine.replace('-', "_").eq_ignore_ascii_case(key)
                })
                .map_or_else(|| key.to_string(), ToString::to_string)
        })
        .collect::<Vec<_>>()
        .join(ply::intake::SEPARATOR)
}

/// One config file the load read: its role, where it is (or would be) and its
/// document, upcast, when it is there.
#[derive(Clone, Debug)]
pub struct FileInput {
    pub role: &'static str,
    pub path: PathBuf,
    pub tree: Option<Value>,
}

/// Everything a load puts into ply's intake, owned, so the layers can be
/// made again (a run on another engine adds one more on top).
#[derive(Clone, Debug)]
pub struct Ingredients {
    pub files: Vec<FileInput>,
    pub environ: Vec<(String, String)>,
    pub config_set: Vec<String>,
    pub declared: Declared,
}

impl Ingredients {
    /// The layers: the defaults at the bottom (none for the layers alone), the
    /// files, the environment, the flags; the refusals intake made are in the
    /// result.
    ///
    /// `held` is told each file layer's role and tree before it is merged and
    /// may take keys out (the project may not say them).
    pub fn intake(
        &self,
        defaults: Option<Value>,
        held: &mut dyn FnMut(&str, &mut Value),
    ) -> Intaken {
        let env = EnvSnapshot::of(self.environ.iter().cloned());
        let rename = |name: &str| spelled(&self.declared, name);
        intake(Sources {
            defaults,
            files: self
                .files
                .iter()
                .map(|file| FileLayer::optional(file.role, file.path.clone(), file.tree.clone()))
                .collect(),
            env: &env,
            env_rules: EnvRules {
                prefix: ENV_PREFIX,
                only: None,
                rename: Some(&rename),
            },
            config_set: &self.config_set,
            coerce: &BySchema,
            filter: held,
        })
    }
}

#[cfg(test)]
#[path = "intake.test.rs"]
mod tests;
