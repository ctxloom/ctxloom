//! `init`'s scaffold and `config edit` (Go's `cli/config.go`,
//! `operations.InitializeProject`). They work on the `.ctxloom` under the
//! working directory and do not load the configuration first: a config that
//! does not load is the very thing `config edit` is for.

use ctxloom_ports::Put;
use library::write::envelope::new_envelope;
use library::write::profile::{profile_path, PROJECT_BUNDLE};
use library::write::scaffold::{self, DEFAULT_REMOTES, SEED_NAME, SEED_PROFILE};

use crate::error::AppError;
use crate::project::{Library, Outcome};
use crate::write::editor::editor_from_env;
use crate::write::views::{ConfigEdited, GitignoreInstalled, ProjectInitialized};
use crate::write::{WriteError, WritePorts};

impl Library {
    fn write_side(&self) -> Result<&WritePorts, AppError> {
        self.ports
            .as_ref()
            .ok_or_else(|| WriteError::NotWired {}.into())
    }

    /// The `.ctxloom/.gitignore` a re-run of `init` gives (step 10c U5):
    /// written whole through the scaffold when it is not what ctxloom
    /// writes; whether it was, and the `.ctxloom` it is in.
    pub fn gitignore_install(&self) -> Outcome<GitignoreInstalled> {
        let result = (|| {
            let scaffold = &self.write_side()?.scaffold;
            let want = scaffold::nested_gitignore();
            let held = scaffold.read(".gitignore").map_err(AppError::Cause)?;
            let written = held.as_deref() != Some(want.as_bytes());
            if written {
                scaffold
                    .write(&[Put::file(".gitignore", want)])
                    .map_err(AppError::Cause)?;
            }
            Ok(GitignoreInstalled {
                app_dir: scaffold.app_dir(),
                written,
            })
        })();
        Outcome {
            result,
            notices: Vec::new(),
        }
    }

    /// `init`'s scaffold (step 10c U6): a project's `.ctxloom` written whole
    /// through the scaffold when its directory is not there, the config
    /// holding what init was `answered`; a directory that is there with its
    /// config is init's re-run, and nothing is written. A directory without
    /// its config (ctxloom's own state is all it holds, say) is finished: each
    /// file it lacks is written and each it has is left as it is. No git: the library is git-free.
    /// The default agent's engine is `engine` (`init --engine`),
    /// claude-code where it is empty; an engine this build does not know
    /// is refused, nothing written.
    pub fn project_init(
        &self,
        engine: &str,
        answered: &scaffold::Answered,
    ) -> Outcome<ProjectInitialized> {
        let result = (|| {
            let scaffold = &self.write_side()?.scaffold;
            let there = !scaffold.is_new().map_err(AppError::Cause)?;
            let existed = there && scaffold.exists("config.yaml").map_err(AppError::Cause)?;
            let mut missing = Vec::new();
            if !existed {
                let engine = if engine.is_empty() {
                    "claude-code"
                } else {
                    engine
                };
                if self.declared.engine(engine).is_none() {
                    return Err(WriteError::ConfigEngine {
                        engine: engine.to_string(),
                        valid: self.declared.names().join(", "),
                    }
                    .into());
                }
                let config = scaffold::initial_config_with(engine, answered);
                let files = scaffold_files(scaffold.as_ref(), config)?;
                if there {
                    // One file a call, as every other write of an existing
                    // tree is ([`Library::scaffold_file`]), the config last:
                    // it is what makes the directory a project, so an init
                    // cut short before it is finished by the next.
                    missing = files.into_iter().map(|put| put.path).collect();
                    missing.sort_by_key(|path| path == "config.yaml");
                } else {
                    scaffold.write(&files).map_err(AppError::Cause)?;
                }
            }
            Ok(ProjectInitialized {
                app_dir: scaffold.app_dir(),
                existed,
                missing,
            })
        })();
        Outcome {
            result,
            notices: Vec::new(),
        }
    }

    /// The one file `path` of init's scaffold, written where the directory
    /// has none ([`Library::project_init`]'s `missing`, one a call); whether
    /// it was written.
    pub fn scaffold_file(
        &self,
        engine: &str,
        answered: &scaffold::Answered,
        path: &str,
    ) -> Outcome<bool> {
        let result = (|| {
            let scaffold = &self.write_side()?.scaffold;
            let engine = if engine.is_empty() {
                "claude-code"
            } else {
                engine
            };
            let config = scaffold::initial_config_with(engine, answered);
            let files = scaffold_files(scaffold.as_ref(), config)?;
            let Some(put) = files.into_iter().find(|put| put.path == path) else {
                return Ok(false);
            };
            scaffold.write(&[put]).map_err(AppError::Cause)?;
            Ok(true)
        })();
        Outcome {
            result,
            notices: Vec::new(),
        }
    }

    /// `config edit`, served (step 10b U3): the config of where it is run
    /// (the project's, else the home's) handed to the editor of the
    /// environment as `config.yaml` (an editor round trip, so the daemon's
    /// write is the Edit need's answer), and what the editor left written
    /// back whole, unparsed: a config that does not load is the very thing
    /// it is for. Left as it was, nothing is written; none to edit is
    /// refused before any editor is asked.
    pub fn config_edited(&self) -> Outcome<ConfigEdited> {
        Outcome {
            result: self.round_tripped(),
            notices: Vec::new(),
        }
    }

    fn round_tripped(&self) -> Result<ConfigEdited, AppError> {
        let ports = self.write_side()?;
        let scope = match self.files.source() {
            ctxloom_ports::Source::Project => ctxloom_ports::Scope::Project,
            _ => ctxloom_ports::Scope::Home,
        };
        let path = self.files.layer_path(scope);
        let Some(layer) = self.files.layer(scope).map_err(AppError::Cause)? else {
            return Err(WriteError::ConfigMissing { path }.into());
        };
        let edited = ports
            .editor
            .edit(&editor_from_env(&self.environ)?, "config.yaml", &layer.text)
            .map_err(AppError::Cause)?;
        let changed = edited != layer.text;
        if changed {
            self.files
                .write_layer(scope, &edited)
                .map_err(AppError::Cause)?;
        }
        Ok(ConfigEdited { path, changed })
    }
}

/// What a new project's `.ctxloom` holds: `config`, the default remotes
/// registry, the project bundle's manifest, the nested `.gitignore` of
/// ctxloom's private state and the seeded default profile, each but the
/// only where `scaffold` has none (one that is there is the project's).
fn scaffold_files(
    scaffold: &dyn ctxloom_ports::Scaffold,
    config: String,
) -> Result<Vec<Put>, AppError> {
    let bundle = format!("content/bundles/v2/{PROJECT_BUNDLE}");
    let mut files = Vec::new();
    if !scaffold.exists("config.yaml").map_err(AppError::Cause)? {
        files.push(Put::file("config.yaml", config));
    }
    if !scaffold.exists("remotes.yaml").map_err(AppError::Cause)? {
        files.push(Put::file("remotes.yaml", DEFAULT_REMOTES));
    }
    let manifest = format!("{bundle}/bundle.yaml");
    if !scaffold.exists(&manifest).map_err(AppError::Cause)? {
        files.push(Put::file(manifest, new_envelope("1.0.0", "")));
    }
    // ctxloom's private state (cache, state, the project id, locks) out of
    // git from the start; one that is there is the project's.
    if !scaffold.exists(".gitignore").map_err(AppError::Cause)? {
        files.push(Put::file(".gitignore", scaffold::nested_gitignore()));
    }
    let seed = format!("{bundle}/{}", profile_path(SEED_NAME));
    if !scaffold.exists(&seed).map_err(AppError::Cause)? {
        files.push(Put::file(seed, SEED_PROFILE));
    }
    Ok(files)
}

#[cfg(test)]
#[path = "configs.test.rs"]
mod tests;
