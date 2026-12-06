//! A re-created repository's root re-bound (owner ruling 2026-11-19, batch
//! 3): where a first `init` names a project at a root whose `.ctxloom` is
//! gone but ctxloom's home still binds the root to another project id (a
//! repository deleted and made again at its place), the registry's old
//! binding is taken out, so the registry binds the root to the id the daemon
//! named. The old project's sessions and store rows stay under the old id,
//! orphaned, until cleaned.
//!
//! The registry's index is taskloom's, and taskloom owns every write to it:
//! this asks taskloom's `manage doctor unbind` and edits no file.

use std::path::Path;

use coded_diagnostic::Report;
use taskloom_cli_client::TaskloomCli;
use tasks_ports::TasksError;

/// `root`'s bindings to any project but `keep` taken out of the registry, by
/// taskloom; whether one was.
pub fn unbind_stale(taskloom: &TaskloomCli, root: &Path, keep: &str) -> Result<bool, TasksError> {
    taskloom.unbind(root, keep)
}

/// [`unbind_stale`] where taskloom's absence is no refusal (owner ruling
/// 2026-12-06): an init still binds without it, and what it could not do is
/// returned, to be said as a warning, in place of the failure. Any other
/// failure is a refusal.
pub fn release_stale(
    taskloom: &TaskloomCli,
    root: &Path,
    keep: &str,
) -> Result<Option<Report>, Report> {
    match unbind_stale(taskloom, root, keep) {
        Ok(_) => Ok(None),
        Err(absent @ TasksError::NotFound { .. }) => Ok(Some(Report::of(&absent))),
        Err(other) => Err(Report::of(&other)),
    }
}

#[cfg(test)]
#[path = "rebind.test.rs"]
mod tests;
