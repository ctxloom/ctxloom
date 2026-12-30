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

/// taskloom's registry index under its own directory: what a rename rewrites.
const INDEX: &str = "projects/index.yaml";

/// The answers given while the index is unchanged: its modification time
/// and length when they were asked (none: no index), and each uid's id.
#[derive(Default)]
struct Answers {
    stamp: Option<(SystemTime, u64)>,
    ids: BTreeMap<String, String>,
}

/// taskloom's registry, in taskloom's own directory (never ctxloom's), its
/// answers kept until the
/// index changes (a lock probe asks for every session, every refresh).
pub(crate) struct RegistryDirs {
    fs: Arc<dyn Fs>,
    taskloom: PathBuf,
    answers: Mutex<Answers>,
}

impl RegistryDirs {
    /// The directories of the projects, as the registry in taskloom's
    /// directory `taskloom` names them.
    pub(crate) fn new(fs: Arc<dyn Fs>, taskloom: &Path) -> RegistryDirs {
        RegistryDirs {
            fs,
            taskloom: taskloom.to_path_buf(),
            answers: Mutex::default(),
        }
    }

    /// The index's modification time and length; none when there is none.
    fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = self.fs.metadata(&self.taskloom.join(INDEX)).ok()?;
        Some((meta.modified, meta.len))
    }

    /// The registry's id for `uid`, asked anew: `uid` itself when taskloom
    /// knows no other (no alias, or an id it would not take).
    fn ask(&self, uid: &str) -> String {
        let environment = project_registry::Environment {
            home: None,
            data_dir: Some(self.taskloom.clone()),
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

/// taskloom's own directory for a daemon with `env`, ctxloom's `home` and the
/// account's `user_home` ([`ctxloom_compose::taskloom_home`]): its
/// `TASKLOOM_HOME`, else `<user home>/.taskloom`, beside ctxloom's own where
/// the account has no home. A `TASKLOOM_HOME` that names ctxloom's own
/// directory (the daemon was started in a shell of the earlier ctxloom)
/// counts as not set, and `say` is given the line that says so.
pub(crate) fn taskloom_dir(
    env: &process_env::EnvSnapshot,
    home: &Path,
    user_home: Option<&Path>,
    say: &mut dyn FnMut(&str),
) -> PathBuf {
    let place = ctxloom_compose::taskloom_home(env, home, user_home);
    if let Some(ignored) = &place.ignored {
        say(&format!(
            "TASKLOOM_HOME names ctxloom's own directory {ignored}: taken as not set, taskloom's data is in {}",
            place.path.as_deref().unwrap_or("its own directory")
        ));
    }
    place
        .path
        .map_or_else(|| home.with_file_name(".taskloom"), PathBuf::from)
}

/// taskloom's own directory ([`taskloom_dir`]) and the directories of the
/// projects as its registry names them, shared by every path factory.
pub(crate) fn registry_dirs(
    fs: &Arc<dyn Fs>,
    env: &process_env::EnvSnapshot,
    (home, user_home): (&Path, Option<&Path>),
    say: &mut dyn FnMut(&str),
) -> (PathBuf, Arc<dyn ProjectDirs>) {
    let taskloom = taskloom_dir(env, home, user_home, say);
    let dirs = Arc::new(RegistryDirs::new(Arc::clone(fs), &taskloom));
    (taskloom, dirs)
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
