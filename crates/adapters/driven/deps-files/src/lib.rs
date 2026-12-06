//! The `DepsFiles` port over the file-system seam.
//!
//! - `<app dir>/remotes.yaml` and `<app dir>/lock.yaml`, written atomically.
//! - The trees installed from remotes, derived and rebuildable:
//!   `<app dir>/cache/bundles/<host and path>/<bundle>/<commit>/`, each marked
//!   with the identity it is the tree of, so the cache can be pruned by what
//!   the lock names. Installing replaces whatever was installed for the
//!   identity, in one rename.
//! - The bundles the project authors, at `<app dir>/content/bundles/v2/`.
//! - [`RecordingDepsFiles`]: the same files, every write recorded and never
//!   made (step 10c U4: the daemon plans a pull where the caller stands,
//!   then makes what it recorded as a sequence of its own).

mod error;
mod installed;
mod local;
mod recording;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::Report;
use deps_ports::{BundleSlot, DepsFiles, RepoTree, Why};
use file_system::{Fs, Kind, Perms};
use os::Mode;
use tidemark::Registry;
use tidemark_files::{Layout, Loader, Value};
use tidemark_yaml::Yaml;

/// The root key a stamped file keeps its version under.
const STAMP_KEY: &str = "schema_version";

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{FilesError, EN_US};
pub use installed::IDENTITY_MARKER;
pub use recording::{Install, Recorded, RecordingDepsFiles};

/// `rel`, a `/`-separated path, below `top`, a step at a time, so the host's
/// own separator joins each step (as the path is shown).
fn below(top: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(top.to_path_buf(), |path, part| path.join(part))
}

/// The directories and files this feature keeps in a project's app dir.
pub struct ProjectFiles {
    fs: Arc<dyn Fs>,
    app_dir: PathBuf,
}

impl ProjectFiles {
    /// The files of the project (or home) whose `.ctxloom` is `app_dir`.
    pub fn new(fs: Arc<dyn Fs>, app_dir: PathBuf) -> ProjectFiles {
        ProjectFiles { fs, app_dir }
    }

    /// Where `install(slot, sha)` puts its tree, below the app directory
    /// (step 10c U4: the daemon's new directory for it).
    pub fn install_path(&self, slot: &deps_ports::BundleSlot, sha: &str) -> String {
        installed::relative_path(self, slot, sha)
    }

    /// The trees `install(slot, sha)` replaces, below the app directory;
    /// nothing is removed.
    pub fn replaced_by(&self, slot: &deps_ports::BundleSlot, sha: &str) -> Vec<String> {
        installed::replaced(self, slot, sha)
    }

    /// What `prune(keep)` would take, removing nothing: each tree below the
    /// app directory, and the identities that would go.
    ///
    /// # Errors
    /// A tree's marker that does not read.
    pub fn prunable(&self, keep: &[(String, String)]) -> Result<(Vec<String>, Vec<String>), Why> {
        installed::prunable(self, keep)
    }

    /// Every file at or below `rel` (below the app directory) with its
    /// bytes, each path below the app directory: what removing `rel` takes.
    ///
    /// # Errors
    /// A directory or file that does not read.
    pub fn files_below(&self, rel: &str) -> Result<Vec<(String, Vec<u8>)>, Why> {
        installed::files_below(self, rel)
    }

    fn read_text(&self, path: &Path) -> Result<Option<String>, Why> {
        match self.fs.read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(FilesError::read(path, e).into()),
        }
    }

    fn write_text(&self, path: &Path, text: &str) -> Result<(), Why> {
        self.fs
            .create_dir_all(&self.app_dir, Mode::from_bits(0o755))
            .map_err(|e| FilesError::make(&self.app_dir, e))?;
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
            .map_err(|e| FilesError::write(path, e).into())
    }

    /// The tidemark-stamped YAML `text` at `path`: where no file is there,
    /// made (stamped, whole or not at all); where one is, saved over,
    /// keeping every byte of it the text does not change. A file at another
    /// version than the text's is refused and left as it is.
    fn write_stamped(&self, path: &Path, text: &str) -> Result<(), Why> {
        let refused = |e: tidemark_files::FilesError| Report::of(&e);
        self.fs
            .create_dir_all(&self.app_dir, Mode::from_bits(0o755))
            .map_err(|e| FilesError::make(&self.app_dir, e))?;
        let layout = Layout::new(Yaml::default()).root_key(STAMP_KEY);
        let version = layout.detect(&mut text.as_bytes()).map_err(refused)?;
        let object = Yaml::default()
            .read(&mut text.as_bytes())
            .map_err(refused)?
            .tree()
            .clone();
        // The text is at its version already (the read model stamped it):
        // the registry reads that version alone and has no step.
        let versions = Registry::<Value>::builder(version, version)
            .build()
            .map_err(|e| Report::of(&e))?;
        let layout = layout.at::<Value>(version);
        if self
            .fs
            .exists(path)
            .map_err(|e| FilesError::read(path, e))?
        {
            let mut opened =
                tidemark_files::load(&*self.fs, path, &layout, &versions).map_err(refused)?;
            opened.object = object;
            tidemark_files::save(&*self.fs, path, &layout, &opened, &versions)
                .map(drop)
                .map_err(refused)
        } else {
            tidemark_files::create(&*self.fs, path, &layout, &object, &versions)
                .map(drop)
                .map_err(refused)
        }
    }

    fn registry_file(&self) -> PathBuf {
        self.app_dir.join("remotes.yaml")
    }

    fn lock_file(&self) -> PathBuf {
        self.app_dir.join("lock.yaml")
    }

    /// The kind of what is at `path`, a link followed; none where nothing is.
    pub(crate) fn kind_of(&self, path: &Path) -> Option<Kind> {
        self.fs.metadata(path).ok().map(|meta| meta.kind)
    }
}

impl DepsFiles for ProjectFiles {
    fn registry_path(&self) -> String {
        self.registry_file().display().to_string()
    }

    fn read_registry(&self) -> Result<Option<String>, Why> {
        self.read_text(&self.registry_file())
    }

    fn write_registry(&self, text: &str) -> Result<(), Why> {
        self.write_stamped(&self.registry_file(), text)
    }

    fn lock_path(&self) -> String {
        self.lock_file().display().to_string()
    }

    fn read_lock(&self) -> Result<Option<String>, Why> {
        self.read_text(&self.lock_file())
    }

    fn write_lock(&self, text: &str) -> Result<(), Why> {
        self.write_text(&self.lock_file(), text)
    }

    fn is_installed(&self, slot: &BundleSlot, sha: &str) -> bool {
        installed::is_installed(self, slot, sha)
    }

    fn install(
        &self,
        slot: &BundleSlot,
        sha: &str,
        tree: &RepoTree,
        executable: &std::collections::BTreeSet<String>,
    ) -> Result<(), Why> {
        installed::install(self, slot, sha, tree, executable)
    }

    fn installed_path(&self, slot: &BundleSlot, sha: &str) -> String {
        installed::path(self, slot, sha)
    }

    fn read_installed(&self, slot: &BundleSlot, sha: &str) -> Result<Option<RepoTree>, Why> {
        installed::read(self, slot, sha)
    }

    fn prune(&self, keep: &[(String, String)]) -> Result<Vec<String>, Why> {
        installed::prune(self, keep)
    }

    fn local_bundle(&self, name: &str) -> Result<Option<String>, Why> {
        local::manifest(self, name)
    }

    fn read_local_bundle(
        &self,
        name: &str,
    ) -> Result<std::collections::BTreeMap<String, Vec<u8>>, Why> {
        local::read(self, name)
    }

    fn is_directory(&self, path: &str) -> bool {
        self.kind_of(Path::new(path)) == Some(Kind::Dir)
    }

    fn exists(&self, path: &str) -> bool {
        self.fs.exists(Path::new(path)).unwrap_or(false)
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
