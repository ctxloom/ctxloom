//! The write side's way into a config file: one section replaced, the rest of
//! the file left as it is, and nothing written that would not read or that
//! replaces a file that does not parse.

use ctxloom_ports::Scope;
use library::config::read;
use library::config::schema;
use library::write::section;
use tidemark_files::Value;

use super::plan::Plan;
use super::{WriteError, WritePorts};
use crate::error::AppError;
use crate::project::Project;

/// Whether a file at `generation` is older than the one this build writes.
fn older_than_current(generation: Option<u32>) -> bool {
    generation.is_some_and(|g| g < library::config::CURRENT)
}

/// Whether the value holds a setting in the form of generation 11, `{ use: KEY, KEY: {..} }`, which an older reader does not know.
fn holds_variant(value: &Value) -> bool {
    match value {
        Value::Map(entries) => entries
            .iter()
            .any(|(key, inner)| key == "use" || holds_variant(inner)),
        Value::Seq(items) => items.iter().any(holds_variant),
        _ => false,
    }
}

impl Project {
    /// The write side's ports, or the refusal that this build has none.
    pub(crate) fn write_ports(&self) -> Result<&WritePorts, AppError> {
        self.ports
            .as_ref()
            .ok_or_else(|| WriteError::NotWired {}.into())
    }

    /// A content write with no project to write into is refused.
    pub(crate) fn require_project(&self) -> Result<(), AppError> {
        if self.no_project() {
            return Err(WriteError::NoProject {}.into());
        }
        Ok(())
    }

    /// The top-level `key` of `scope`'s config file, changed by `edit`: given
    /// what the file holds there (none where it holds nothing), it answers the
    /// section to leave, or none to take the key out. The file is rewritten
    /// only where that changes it; the section is written with its keys sorted
    /// and the rest of the file as it was. A file that does not parse, or a
    /// result that would break the schema, is refused and the file is as it
    /// was. The path of the file written, as shown.
    pub(crate) fn update_config(
        &self,
        scope: Scope,
        key: &str,
        edit: impl FnOnce(Option<Value>) -> Result<Option<Value>, AppError>,
    ) -> Result<String, AppError> {
        let path = self.files.layer_path(scope);
        let held = self.files.layer(scope).map_err(AppError::Cause)?;
        let text = held.map(|layer| layer.text).unwrap_or_default();
        let corrupt = |cause: &dyn std::fmt::Display| -> AppError {
            WriteError::ConfigCorrupt {
                path: path.clone(),
                cause: cause.to_string(),
            }
            .into()
        };
        // A file of an older generation is brought to this one before it is
        // edited, so an edit in the new shapes never lands in an old file.
        let original = text;
        let text = match self.keep_format {
            true => original.clone(),
            false => section::upgraded(&original).map_err(|e| corrupt(&e))?,
        };
        let current = section::section(&text, key).map_err(|e| corrupt(&e))?;
        let base = section::stamped(&text).map_err(|e| corrupt(&e))?;
        let held_generation = section::section(&text, "schema_version")
            .ok()
            .flatten()
            .and_then(|v| v.text())
            .and_then(|t| t.trim().parse::<u32>().ok());
        let next = match edit(current)? {
            Some(value) if self.keep_format && older_than_current(held_generation) && holds_variant(&value) => {
                return Err(WriteError::ConfigBreaks {
                    violations: format!(
                        "\n  - [config] {path}: the file is at format version {}, and what this writes (a setting of a program, in the form `use:`) needs version {}; ctxloom-next keeps the version of a file that it shares with another ctxloom, so it was not written. Bring the file to the newest version with that ctxloom first",
                        held_generation.unwrap_or_default(),
                        library::config::CURRENT
                    ),
                }
                .into());
            }
            Some(value) => section::set_section(&base, key, &value),
            None => section::remove_section(&base, key),
        }
        .map_err(|e| corrupt(&e))?;
        if next == original {
            return Ok(path);
        }
        let read = read::read(&next).map_err(|e| corrupt(&e))?;
        let violations: Vec<String> = read
            .into_iter()
            .flat_map(|layer| schema::validate(&layer.tree))
            .map(|v| format!("\n  - [config] {}", v.text(&path)))
            .collect();
        if !violations.is_empty() {
            return Err(WriteError::ConfigBreaks {
                violations: violations.concat(),
            }
            .into());
        }
        self.files
            .write_layer(scope, &next)
            .map_err(AppError::Cause)?;
        Ok(path)
    }
}

impl Project {
    /// The plan over the tree of the bundle `name` as it is now, to change
    /// it. One of ctxloom's built-in bundles is read-only, and refused.
    pub(crate) fn plan_of(&self, name: &str) -> Result<Plan, AppError> {
        self.writable(name)?;
        self.plan_to_read(name)
    }

    /// The refusal of a write to one of ctxloom's built-in bundles (rulings
    /// 110, 111), naming where a project bundle of its name, which overrides
    /// it, would go; nothing for any other.
    pub(crate) fn writable(&self, name: &str) -> Result<(), AppError> {
        if !self.catalog.is_builtin(name) {
            return Ok(());
        }
        // A built-in bundle's name is one step: its directory's parent is
        // the bundles directory.
        let dir = crate::shown::parent(&self.content.bundle_dir(name)).to_string();
        Err(WriteError::BuiltinReadOnly {
            bundle: name.to_string(),
            origin: library::builtin::ORIGIN.to_string(),
            dir,
        }
        .into())
    }

    /// The plan over the tree of the bundle `name` as it is now, to read
    /// (an export): a built-in one's files are the ones ctxloom ships.
    pub(crate) fn plan_to_read(&self, name: &str) -> Result<Plan, AppError> {
        if self.catalog.is_builtin(name) {
            let files = library::builtin::files(name).unwrap_or_default();
            return Ok(Plan::of(files, Default::default()));
        }
        let files = self.content.read_tree(name).map_err(AppError::Cause)?;
        // The skills' metadata's declarations, never a mode on disk (owner ruling
        // 2026-11-12).
        let exec = library::write::skill::declared_executables(&files);
        Ok(Plan::of(files, exec))
    }

    /// The plan's changes handed to the port, once the tree they leave is
    /// seen to read: a write never leaves a bundle that does not load. A plan
    /// that changed nothing hands over nothing.
    pub(crate) fn commit(&self, name: &str, plan: Plan) -> Result<(), AppError> {
        if plan.is_unchanged() {
            return Ok(());
        }
        library::tree::read_tree(name, plan.files()).map_err(|cause| {
            AppError::BundleUnreadable {
                ask: name.to_string(),
                cause: Box::new(cause),
            }
        })?;
        self.content
            .apply(name, &plan.into_changes())
            .map_err(AppError::Cause)
    }
}

#[cfg(test)]
#[path = "configfile.test.rs"]
mod tests;
