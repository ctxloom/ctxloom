//! What a request that was killed leaves, and the next start's clearing of it: containers and networks by ctxloom's label, and the
//! request's worktree and home by a record that it writes beside its worktree as soon as it has a home, and takes away at its end. Both
//! are cleared only where the owner is gone (its lock is let go when its process ends, however it ends), never what a living request
//! made. The worktree is ended by the rule of a request that ended: it goes with its branch if nothing changed and nothing was
//! committed, else it stays and is named. Nothing committed is lost.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use container_app::Containers;
use container_ports::ContainerRuntime;
use file_system::{Fs, Perms};
use git_cli::Runner;
use os::Mode;
use tree_ports::{IgnoredRule, WorkerTrees};

use super::tree::{Ended, OneOffTree};

const SUFFIX: &str = ".request";

/// Where the record of the request of `owner` is.
pub(crate) fn record_path(trees_dir: &Path, owner: &str) -> PathBuf {
    trees_dir.join(format!("{owner}{SUFFIX}"))
}

/// Writes the record: the owner, the home, and the tree when there is one.
pub(crate) fn write(
    fs: &Arc<dyn Fs>,
    trees_dir: &Path,
    owner: &str,
    home: &Path,
    tree: Option<&OneOffTree>,
) -> Result<(), String> {
    fs.create_dir_all(trees_dir, Mode::DIR)
        .map_err(|e| format!("{}: {e}", trees_dir.display()))?;
    let text = serde_json::json!({
        "owner": owner,
        "home": home.display().to_string(),
        "tree": tree.map(OneOffTree::marker),
    })
    .to_string();
    let at = record_path(trees_dir, owner);
    fs.write_atomic(&at, text.as_bytes(), Perms::Exact(Mode::FILE))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Writes the record before the tree is made: the owner, the home and the name of the tree that is about to be made, so that a
/// request killed between the making and the record is found by it. `write` replaces it once the tree is there.
pub(crate) fn write_intent(
    fs: &Arc<dyn Fs>,
    trees_dir: &Path,
    owner: &str,
    home: &Path,
    site: &tree_ports::WorkerSite,
) -> Result<(), String> {
    fs.create_dir_all(trees_dir, Mode::DIR)
        .map_err(|e| format!("{}: {e}", trees_dir.display()))?;
    let text = serde_json::json!({
        "owner": owner,
        "home": home.display().to_string(),
        "tree": null,
        "intent": {
            "project": site.orchestrator_dir.display().to_string(),
            "worker": site.worker,
        },
    })
    .to_string();
    let at = record_path(trees_dir, owner);
    fs.write_atomic(&at, text.as_bytes(), Perms::Exact(Mode::FILE))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// What the clearing needs of the machine.
pub(crate) struct Clearing<'a> {
    pub containers: &'a Containers,
    pub runtime: &'a dyn ContainerRuntime,
    pub fs: &'a Arc<dyn Fs>,
    pub trees: &'a dyn WorkerTrees,
    pub git: &'a Runner,
    pub rule: &'a IgnoredRule,
    pub trees_dir: &'a Path,
}

impl Clearing<'_> {
    /// Clears what a killed request left, and says what it did, a line for each thing worth telling.
    pub(crate) fn clear(&self) -> Vec<String> {
        let mut said = Vec::new();
        // The boxes and networks first: a worktree that a box still holds is not looked at before it is gone. If they could not be
        // cleared, nothing is shown to be gone: the trees, homes and records stay for the next start, and it is said.
        match self.containers.clear_leftovers(self.runtime) {
            Ok(done) if done.removed > 0 => said.push(format!(
                "cleared what an earlier request left: {} container or network",
                done.removed
            )),
            Ok(_) => {}
            Err(e) => {
                said.push(format!(
                    "what an earlier request left could not be cleared, and its worktrees stay until it can: {e}"
                ));
                return said;
            }
        }
        let Ok(entries) = self.fs.read_dir(self.trees_dir) else {
            return said;
        };
        for entry in entries {
            if !entry.name.to_string_lossy().ends_with(SUFFIX) {
                continue;
            }
            let at = self.trees_dir.join(&entry.name);
            let Some(left) = self
                .fs
                .read_to_string(&at)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            else {
                continue;
            };
            let owner = left
                .get("owner")
                .and_then(|o| o.as_str())
                .unwrap_or_default();
            let owners = &*self.containers.owners;
            if owner.is_empty() || !owners.mine(owner) || !owners.is_gone(owner) {
                continue;
            }
            let intended = left.get("intent").and_then(|i| {
                Some(tree_ports::WorkerSite {
                    worker: i.get("worker")?.as_str()?.to_owned(),
                    orchestrator_dir: PathBuf::from(i.get("project")?.as_str()?),
                    trees_dir: self.trees_dir.to_path_buf(),
                })
            });
            if let Some(tree) = left
                .get("tree")
                .and_then(|t| OneOffTree::from_marker(t, self.trees_dir))
                .or_else(|| intended.and_then(|site| OneOffTree::from_site(self.fs, &site)))
            {
                match tree.end(self.trees, self.fs, self.git, self.rule) {
                    Ended::Gone => {}
                    Ended::Kept { line, .. } => {
                        said.push(format!("left by a request that was ended: {line}"));
                    }
                }
            }
            if let Some(home) = left.get("home").and_then(|h| h.as_str()) {
                let _ = self.fs.remove_dir_all(Path::new(home));
            }
            let _ = self.fs.remove_file(&at);
            self.containers.way.files.drop_owned(owner);
            owners.forget(owner);
        }
        said
    }
}

#[cfg(test)]
#[path = "left.test.rs"]
mod tests;
