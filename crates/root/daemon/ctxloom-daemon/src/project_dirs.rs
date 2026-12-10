//! The id a project's directories are named by, for the uid its streams are
//! keyed by: the one resolver the daemon's path factories call (owner ruling
//! 2026-12-09).
//!
//! DIRECTORY NAMING IS TASKLOOM'S; IDENTITY IS THE ID-MOVED FACT. taskloom's
//! registry renamed the directory and keeps the old id as an alias of the
//! new, so it is asked (a pinned read, which follows aliases) what the
//! directory is called now. Which project a client means is never decided
//! here: that is the project stream's `ProjectIdMoved`
//! (`daemon_api::Api::resolve_project`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use file_system::Fs;
use ports::ProjectIdentity;
use session_ports::ProjectDirs;

/// taskloom's registry index under the home: what a rename rewrites.
const INDEX: &str = "projects/index.yaml";

/// The answers given while the index is unchanged: its modification time
/// and length when they were asked (none: no index), and each uid's id.
#[derive(Default)]
struct Answers {
    stamp: Option<(SystemTime, u64)>,
    ids: BTreeMap<String, String>,
}

/// taskloom's registry under the ctxloom home, its answers kept until the
/// index changes (a lock probe asks for every session, every refresh).
pub(crate) struct RegistryDirs {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    answers: Mutex<Answers>,
}

impl RegistryDirs {
    /// The directories of the projects under the ctxloom home `home`.
    pub(crate) fn new(fs: Arc<dyn Fs>, home: &Path) -> RegistryDirs {
        RegistryDirs {
            fs,
            home: home.to_path_buf(),
            answers: Mutex::default(),
        }
    }

    /// The index's modification time and length; none when there is none.
    fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = self.fs.metadata(&self.home.join(INDEX)).ok()?;
        Some((meta.modified, meta.len))
    }

    /// The registry's id for `uid`, asked anew: `uid` itself when taskloom
    /// knows no other (no alias, or an id it would not take).
    fn ask(&self, uid: &str) -> String {
        let environment = project_registry::Environment {
            home: None,
            data_dir: Some(self.home.clone()),
            root: None,
            project_id: None,
        };
        ctxloom_compose::registry(Arc::clone(&self.fs), environment, harp_names::HarpNames)
            .for_read(Some(uid))
            .ok()
            .flatten()
            .map_or_else(|| uid.to_string(), |project| project.id)
    }
}

impl ProjectDirs for RegistryDirs {
    fn dir_of(&self, project_id: &str) -> String {
        let stamp = self.stamp();
        let mut answers = self
            .answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if answers.stamp != stamp {
            *answers = Answers {
                stamp,
                ids: BTreeMap::new(),
            };
        }
        if let Some(id) = answers.ids.get(project_id) {
            return id.clone();
        }
        let id = self.ask(project_id);
        answers.ids.insert(project_id.to_string(), id.clone());
        id
    }
}

#[cfg(test)]
#[path = "project_dirs.test.rs"]
mod tests;
