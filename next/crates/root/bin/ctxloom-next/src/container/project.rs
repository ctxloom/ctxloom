//! The project of the folder that the command is run in, as the containers see it: where its dev container lies, and whether the
//! person trusts it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use container_ports::{DevcontainerFile, ProjectFiles, RuntimeError};
use file_system::{Fs, Kind};
use process_env::EnvSnapshot;
use worker_host::Places;

use crate::real::libraries_of;

/// The dev container's own folder and file, where the specification puts them.
const FOLDER: &str = ".devcontainer";
const FILE: &str = "devcontainer.json";

pub struct ProjectHere {
    pub fs: Arc<dyn Fs>,
    pub env: Arc<EnvSnapshot>,
    pub folder: PathBuf,
    /// The person's own settings.
    pub data: PathBuf,
}

impl ProjectHere {
    pub fn new(
        fs: &Arc<dyn Fs>,
        places: &Places,
        env: Arc<EnvSnapshot>,
        folder: PathBuf,
    ) -> ProjectHere {
        ProjectHere {
            fs: Arc::clone(fs),
            env,
            folder,
            data: places.root().to_path_buf(),
        }
    }

    /// A regular file of the project: a link is not one, and is not followed (a project could point it at a file of the person's).
    fn is_file(&self, path: &Path) -> bool {
        self.fs
            .symlink_metadata(path)
            .is_ok_and(|meta| meta.kind == Kind::File)
    }

    /// The files that may be a dev container, in the order of the specification.
    fn candidates(&self) -> Vec<(String, PathBuf)> {
        let direct = [
            (FOLDER.to_owned(), format!("{FOLDER}/{FILE}")),
            (String::new(), format!(".{FILE}")),
        ];
        let mut found: Vec<(String, PathBuf)> = direct
            .into_iter()
            .map(|(dir, path)| (dir, self.folder.join(path)))
            .filter(|(_, path)| self.is_file(path))
            .collect();
        if !found.is_empty() {
            return found;
        }
        let mut inside: Vec<String> = self
            .fs
            .read_dir(&self.folder.join(FOLDER))
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.name.to_string_lossy().into_owned())
            .filter(|name| self.is_file(&self.folder.join(FOLDER).join(name).join(FILE)))
            .collect();
        inside.sort();
        found.extend(inside.into_iter().map(|name| {
            (
                format!("{FOLDER}/{name}"),
                self.folder.join(FOLDER).join(&name).join(FILE),
            )
        }));
        found
    }
}

impl ProjectFiles for ProjectHere {
    fn devcontainer(&self) -> Result<Option<DevcontainerFile>, RuntimeError> {
        let found = self.candidates();
        let unreadable = |path: &Path, e: &dyn std::fmt::Display| RuntimeError::Files {
            path: path.display().to_string(),
            ext_err_txt: e.to_string(),
        };
        match found.as_slice() {
            [] => Ok(None),
            [(dir, path)] => {
                let text = self
                    .fs
                    .read_to_string(path)
                    .map_err(|e| unreadable(path, &e))?;
                let relative = path
                    .strip_prefix(&self.folder)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                Ok(Some(DevcontainerFile {
                    dir: dir.clone(),
                    text,
                    path: relative,
                }))
            }
            several => Err(RuntimeError::Files {
                path: self.folder.join(FOLDER).display().to_string(),
                ext_err_txt: format!(
                    "more than one dev container, and none of them first: {}",
                    several
                        .iter()
                        .map(|(_, p)| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }),
        }
    }

    fn trusted(&self) -> bool {
        let Ok(settings) = worker_config::read_settings(self.fs.as_ref(), &self.data) else {
            return false;
        };
        let libraries = libraries_of(&self.fs, &self.env, "");
        let home = libraries.home_for(&settings.library_dir);
        libraries.trusts(&self.folder, &home, &settings.trusted)
    }

    fn folder(&self) -> PathBuf {
        self.folder.clone()
    }
}
