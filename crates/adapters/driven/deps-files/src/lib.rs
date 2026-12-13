//! The `DepsFiles` port over the file-system seam.
//!
//! - `<app dir>/remotes.yaml` and `<app dir>/lock.yaml`, tidemark-stamped:
//!   made whole or not at all, saved over without losing what the write does
//!   not change.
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

/// The oldest lock a write lifts: the read model's own oldest generation.
/// The text written is the whole lock at its current version, so the step
/// from an older file carries nothing across.
const LOCK_OLDEST: u32 = 2;

/// The oldest `remotes.yaml` generation a write lifts to the current one.
const REGISTRY_OLDEST: u32 = 1;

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
    /// Asked before any read; none, the files are read as they are.
    guard: Option<LayoutGuard>,
}

/// What a reader of the home's files asks first: whether the home's layout may be read at all.
pub type LayoutGuard = Arc<dyn Fn() -> Result<(), Why> + Send + Sync>;

impl ProjectFiles {
    /// The files of the project (or home) whose `.ctxloom` is `app_dir`.
    pub fn new(fs: Arc<dyn Fs>, app_dir: PathBuf) -> ProjectFiles {
        ProjectFiles {
            fs,
            app_dir,
            guard: None,
        }
    }

    /// This, asking `guard` before every read: the home's, so a home that has not been migrated
    /// is refused and its remotes and lock are never read as absent.
    #[must_use]
    pub fn guarded(self, guard: LayoutGuard) -> ProjectFiles {
        ProjectFiles {
            guard: Some(guard),
            ..self
        }
    }

    fn check_layout(&self) -> Result<(), Why> {
        self.guard.as_ref().map_or(Ok(()), |guard| guard())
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
        self.check_layout()?;
        match self.fs.read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(FilesError::read(path, e).into()),
        }
    }

    /// The tidemark-stamped YAML `text` at `path`: where no file is there,
    /// made (stamped, whole or not at all); where one is, saved over,
    /// keeping every byte of it the text does not change. A file at another
    /// version newer than the text's is refused and left as it is, and so is
    /// one older than `oldest` (none: the text's own version only); an older
    /// one it reads is lifted to the text's by the save.
    fn write_stamped(&self, path: &Path, text: &str, oldest: Option<u32>) -> Result<(), Why> {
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
        let oldest = oldest.map_or(version, |oldest| oldest.min(version));
        let mut steps = Registry::<Value>::builder(oldest, version);
        for from in oldest..version {
            steps = steps.forward::<Value, Value>(from);
        }
        let versions = steps.build().map_err(|e| Report::of(&e))?;
        let layout = (oldest..=version).fold(layout, |layout, v| layout.at::<Value>(v));
        if self
            .fs
            .exists(path)
            .map_err(|e| FilesError::read(path, e))?
        {
            if self.holds_no_document(path)? {
                return self
                    .fs
                    .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::PRIVATE_FILE))
                    .map_err(|e| FilesError::write(path, e).into());
            }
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

    /// Whether the file at `path` holds nothing but blank lines and comments:
    /// the read model reads that as no document, so a write over it is a
    /// first write (the file is replaced whole, as a made one is).
    fn holds_no_document(&self, path: &Path) -> Result<bool, Why> {
        let text = self.read_text(path)?.unwrap_or_default();
        Ok(text
            .lines()
            .all(|line| matches!(line.trim_start().chars().next(), None | Some('#'))))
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
        self.write_stamped(&self.registry_file(), text, Some(REGISTRY_OLDEST))
    }

    fn lock_path(&self) -> String {
        self.lock_file().display().to_string()
    }

    fn read_lock(&self) -> Result<Option<String>, Why> {
        self.read_text(&self.lock_file())
    }

    fn write_lock(&self, text: &str) -> Result<(), Why> {
        self.write_stamped(&self.lock_file(), text, Some(LOCK_OLDEST))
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
        self.check_layout()?;
        installed::read(self, slot, sha)
    }

    fn prune(&self, keep: &[(String, String)]) -> Result<Vec<String>, Why> {
        installed::prune(self, keep)
    }

    fn local_bundle(&self, name: &str) -> Result<Option<String>, Why> {
        self.check_layout()?;
        local::manifest(self, name)
    }

    fn read_local_bundle(
        &self,
        name: &str,
    ) -> Result<std::collections::BTreeMap<String, Vec<u8>>, Why> {
        self.check_layout()?;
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
