//! The id a project's directories are named by, asked of taskloom's
//! registry in a temporary home.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::Fs;
use os::Mode;
use session_ports::ProjectDirs;

use super::RegistryDirs;

const UID: &str = "high-tight-gulf";
const HARP: &str = "crushing-unhappy-switch";

fn fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

struct World {
    _root: file_system::Rooted,
    fs: Arc<dyn Fs>,
    home: PathBuf,
}

impl World {
    fn new() -> World {
        let root = file_system::Rooted::temp().unwrap();
        let fs = fs();
        let home = fs.canonicalize(root.root()).unwrap().join(".taskloom");
        let entry = home.join("projects").join(UID).join("sessions");
        fs.create_dir_all(&entry, Mode::from_bits(0o755)).unwrap();
        World {
            _root: root,
            fs,
            home,
        }
    }

    fn rename(&self) {
        let environment = project_registry::Environment {
            home: None,
            data_dir: Some(self.home.clone()),
            root: None,
            project_id: None,
        };
        ctxloom_compose::registry(Arc::clone(&self.fs), environment, harp_names::HarpNames)
            .rename_project(UID, HARP, true)
            .unwrap();
    }
}

// A project taskloom never renamed is named by its own id; one it renamed,
// by its new id, asked of the registry's alias: the answer follows the
// registry as soon as it changes, though an earlier answer was kept.
#[test]
fn a_projects_directories_are_named_as_taskloom_names_them_now() {
    let w = World::new();
    let dirs = RegistryDirs::new(Arc::clone(&w.fs), &w.home);
    assert_eq!(dirs.dir_of(UID), UID);
    w.rename();
    assert_eq!(dirs.dir_of(UID), HARP);
    assert_eq!(dirs.dir_of(HARP), HARP);
}

// An id that is no project id taskloom would take is named by itself.
#[test]
fn an_id_taskloom_would_not_take_is_named_by_itself() {
    let w = World::new();
    let dirs = RegistryDirs::new(Arc::clone(&w.fs), &w.home);
    assert_eq!(dirs.dir_of("old:marker"), "old:marker");
}
