//! What a request that was killed leaves, and the next start's clearing of it: containers and networks by ctxloom's label, and the
//! request's worktree and home by a record that it writes beside its worktree as soon as it has a home, and takes away at its end. Both
//! are cleared only where the owner is gone (its lock is let go when its process ends, however it ends), never what a living request
//! made. The worktree is ended by the rule of a request that ended: it goes with its branch if nothing changed and nothing was
//! committed, else it stays and is named. Nothing committed is lost.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use container_app::Containers;
use container_ports::ContainerRuntime;
use file_system::{Fs, Perms};
use git_cli::Runner;
use os::Mode;
use tree_ports::{IgnoredRule, WorkerTrees};

use super::bring::{Bring, Brought, Limits};
use super::repository::{boxes_dir, BoxRepository};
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
    /// The command that clears: its id names the boxes that it makes, and is the label by which a later start finds one that it left.
    pub owner: &'a str,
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
        // What the boxes of requests that ended committed comes in before their trees are judged: a tree that was made for the work
        // is counted by what is on its branch.
        let mut unbrought = self.bring_in(&mut said);
        let Ok(entries) = self.fs.read_dir(self.trees_dir) else {
            return self.rest(unbrought, said);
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
                let brought = unbrought.remove(&tree.site().worker).unwrap_or_default();
                match tree.end(self.trees, self.fs, self.git, self.rule, &brought) {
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
        self.rest(unbrought, said)
    }

    /// Brings in what the repositories of requests that are gone hold: the box of each is shown gone (above), and the repository is
    /// read by a second box of the image that the request had. A repository that cannot be brought in stays, and is named with why.
    fn bring_in(&self, said: &mut Vec<String>) -> BTreeMap<String, Brought> {
        let mut unbrought = BTreeMap::new();
        let owners = &*self.containers.owners;
        for record in BoxRepository::records(self.fs, self.trees_dir) {
            if !owners.mine(&record.owner) || !owners.is_gone(&record.owner) {
                continue;
            }
            let site = record.site();
            let repository = BoxRepository::named(&site, record.common.clone());
            let brought = Bring {
                fs: self.fs,
                git: self.git,
                runtime: self.runtime,
                image: &record.image,
                owner: self.owner,
                site: &site,
                repository: &repository,
                folder: &record.folder,
                branch: &record.branch,
                base: &record.base,
                limits: Limits::default(),
            }
            .bring_and_settle();
            for line in &brought.lines {
                said.push(format!("left by a request that was ended: {line}"));
            }
            if brought.stays.is_some() || brought.half_done {
                unbrought.insert(record.worker, brought);
            }
        }
        unbrought
    }

    /// What is left to say: the repositories that stay and no tree of a record that was found names them.
    fn rest(&self, unbrought: BTreeMap<String, Brought>, mut said: Vec<String>) -> Vec<String> {
        for (worker, brought) in unbrought {
            let Some(why) = brought.stays else {
                continue;
            };
            let at = boxes_dir(self.trees_dir).join(&worker).join("repository");
            said.push(crate::tell::visible(
                &format!(
                    "left by a request that was ended: what it committed could not be brought in: {why}; its repository stays in {}",
                    at.display()
                ),
                2000,
            ));
        }
        said
    }
}

#[cfg(test)]
#[path = "left.test.rs"]
mod tests;
