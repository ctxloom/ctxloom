//! The `ConfigFiles` port over the file-system seam (S1): where the project's
//! `.ctxloom` is, and its layered `config.yaml` files (the home's, then the
//! project's).
//!
//! Finding the app dir (Go's `configload/appdir.go`):
//!
//! 1. `CTXLOOM_ROOT`, when it names a directory that exists, is the project's
//!    root, and `<root>/.ctxloom` its app dir whether it exists yet or not.
//!    One that does not is ignored (and said by the caller).
//! 2. Otherwise the nearest `.ctxloom` directory up from the working
//!    directory, stopping at the temporary directory (shared scratch space,
//!    never a project) and at the first git root that holds none: a
//!    directory in a nested repository never adopts an enclosing `.ctxloom`
//!    (owner ruling 2026-11-20). A `.git` directory or file marks a root (a
//!    worktree's is a file).
//!    The walk never adopts the user's own home's `.ctxloom` nor ctxloom's own data
//!    directory (`CTXLOOM_DATA_DIR`): those are theirs, a project root only when
//!    `CTXLOOM_ROOT` (or `--root`) names it.
//! 3. Otherwise ctxloom's data directory (no project).
//!
//! Finding is a read: nothing is created.

mod error;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ctxloom_ports::{
    ConfigFiles, Failure, LayerText, ProjectDotenvText, Put, Scaffold, Scope, Source,
};
use file_system::{Fs, Kind, Perms};
use os::Mode;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{ConfigFileError, EN_US};

/// The name of the app directory.
pub const APP_DIR_NAME: &str = ".ctxloom";

/// What marks a git root: a directory, or a file in a worktree.
const GIT_MARKER: &str = ".git";

/// The name of the config file in it.
pub const CONFIG_FILE_NAME: &str = "config.yaml";

/// The home library's directory inside ctxloom's data directory (D-layout):
/// the user's own config, remotes, lock and bundles, a repository of its own.
/// The store, the daemon's state, sessions, held facts, worktrees and keys
/// are its siblings and are never in it.
pub const HOME_LIBRARY_DIR: &str = "library";

/// The home library's secrets overlay (D-secrets): an MCP server's secret
/// values, `secrets/<server>.yaml`, mode 0600, untracked, never mounted into a
/// run that does not read servers.
pub const SECRETS_DIR: &str = "secrets";

/// What the data directory's root held of the library before D-layout moved
/// it into [`HOME_LIBRARY_DIR`].
const OLD_LAYOUT: [&str; 4] = ["config.yaml", "remotes.yaml", "lock.yaml", "content"];

/// Whether the data directory `home` still holds files of its library at its
/// root (the layout before D-layout) that its library directory does not hold
/// too: the home that `ctxloom library migrate` moves. A library directory
/// that exists but lacks what the root holds (made empty by anything) does not
/// hide the old files: a home that moved is never read as empty.
///
/// A migration cut off after its library was put in place leaves the originals
/// at the root beside a backup directory: that home is refused too, until the
/// next `ctxloom library migrate` finishes moving them.
pub fn holds_old_layout(fs: &dyn Fs, home: &Path) -> bool {
    let library = home_library(home);
    let unfinished = fs.metadata(&home.join(MIGRATION_BACKUP_DIR)).is_ok();
    OLD_LAYOUT.iter().any(|name| {
        fs.metadata(&home.join(name)).is_ok()
            && (unfinished || fs.metadata(&library.join(name)).is_err())
    })
}

/// Where `ctxloom library migrate` keeps the originals it moved, beside the library, with the
/// manifest that says the way back.
pub const MIGRATION_BACKUP_DIR: &str = "library-pre-migrate";

/// What the old layout held that is read where it is: the home config, lifted into the library's
/// place on read ([`ConfigFilesFs`]). Every other old file is refused until it is migrated.
const READ_IN_PLACE: [&str; 1] = [CONFIG_FILE_NAME];

/// The refusal of a home that still holds its library files (other than its config, which is
/// read from the old place) at the old place, naming the verb that moves them: what every reader
/// of the home answers with, so a home that moved is never read as empty.
pub fn refuse_old_layout(fs: &dyn Fs, home: &Path) -> Result<(), Failure> {
    let library = home_library(home);
    let unfinished = fs.metadata(&home.join(MIGRATION_BACKUP_DIR)).is_ok();
    let first = OLD_LAYOUT
        .iter()
        .filter(|name| !READ_IN_PLACE.contains(name))
        .map(|name| home.join(name))
        .find(|at| {
            fs.metadata(at).is_ok()
                && (unfinished
                    || at
                        .file_name()
                        .is_some_and(|name| fs.metadata(&library.join(name)).is_err()))
        });
    match first {
        None => Ok(()),
        Some(path) => Err(Box::new(ConfigFileError::HomeNotMigrated {
            path: path.display().to_string(),
            library: library.display().to_string(),
        })),
    }
}

/// The home library of the data directory `home`: where the home layer's
/// config and the home's bundles are, and the app dir when there is no project.
pub fn home_library(home: &Path) -> PathBuf {
    home.join(HOME_LIBRARY_DIR)
}

/// What finding the app dir needs of the process.
#[derive(Clone, Debug)]
pub struct Surroundings {
    /// `CTXLOOM_ROOT`, as given (empty counts as unset).
    pub root_env: Option<String>,
    pub cwd: PathBuf,
    /// ctxloom's data directory (`CTXLOOM_DATA_DIR`, else `<account home>/.ctxloom`):
    /// the store's, the home config layer's.
    pub home: PathBuf,
    /// The user's own home directory (the account's, whose `.ctxloom` is
    /// ctxloom's data directory only when `CTXLOOM_DATA_DIR` names none): the walk never adopts its
    /// `.ctxloom` as a project. `CTXLOOM_ROOT` (or `--root`) naming it does.
    pub user_home: Option<PathBuf>,
    /// `CTXLOOM_ROOT` was named on purpose (`--root`), not inherited from a
    /// session: it is never given way to the working directory.
    pub root_pinned: bool,
    /// The OS temporary directory.
    pub temp_root: PathBuf,
}

/// An app dir found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AppDir {
    pub path: PathBuf,
    pub source: Source,
    /// `CTXLOOM_ROOT` named a directory that is not there.
    pub ignored_root: Option<String>,
}

/// `CTXLOOM_ROOT` given way to the working directory's repository.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RootOverride {
    /// `CTXLOOM_ROOT`, as given.
    pub ctxloom_root: PathBuf,
    /// The root of the repository the working directory is in.
    pub cwd_repository: PathBuf,
}

/// Where `CTXLOOM_ROOT` gives way (owner ruling 2026-11-29, "cwd wins across
/// git roots"): it names a directory, was not named on purpose, and the
/// working directory is neither inside it nor in a git repository it is
/// also in (a linked worktree shares its repository's common directory:
/// ctxloom's scratch checkouts are such worktrees of the project), but is in
/// another. A working directory in no repository never overrides it.
pub fn root_overridden(fs: &dyn Fs, around: &Surroundings) -> Option<RootOverride> {
    let root = Path::new(around.root_env.as_deref().filter(|r| !r.is_empty())?);
    if around.root_pinned || !fs.metadata(root).is_ok_and(|m| m.kind == Kind::Dir) {
        return None;
    }
    let resolved = |dir: &Path| fs.canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if resolved(&around.cwd).starts_with(resolved(root)) {
        return None;
    }
    let cwd_repository = around
        .cwd
        .ancestors()
        .find(|d| project_dir::holds_entry(fs, d, GIT_MARKER))?;
    let same =
        repository_of(fs, root).is_some_and(|r| Some(r) == repository_of(fs, cwd_repository));
    (!same).then(|| RootOverride {
        ctxloom_root: root.to_path_buf(),
        cwd_repository: cwd_repository.to_path_buf(),
    })
}

/// The git directory shared by the repository `dir` is in: its own `.git`,
/// or a linked worktree's common directory, canonical.
fn repository_of(fs: &dyn Fs, dir: &Path) -> Option<PathBuf> {
    let top = dir
        .ancestors()
        .find(|d| project_dir::holds_entry(fs, d, GIT_MARKER))?;
    let dot_git = top.join(GIT_MARKER);
    let resolved = |p: &Path| fs.canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if fs.metadata(&dot_git).is_ok_and(|m| m.kind == Kind::Dir) {
        return Some(resolved(&dot_git));
    }
    let text = String::from_utf8(fs.read(&dot_git).ok()?).ok()?;
    let git_dir = top.join(text.trim().strip_prefix("gitdir:")?.trim());
    Some(match fs.read(&git_dir.join("commondir")) {
        Ok(bytes) => resolved(&git_dir.join(String::from_utf8_lossy(&bytes).trim())),
        Err(_) => resolved(&git_dir),
    })
}

/// Find the app dir.
pub fn find_app_dir(fs: &dyn Fs, around: &Surroundings) -> AppDir {
    let is_dir = |path: &Path| fs.metadata(path).is_ok_and(|m| m.kind == Kind::Dir);
    let mut ignored_root = None;
    let overridden = root_overridden(fs, around).is_some();
    // Given way, the working directory's own repository is found below.
    if let Some(root) = around
        .root_env
        .as_deref()
        .filter(|r| !r.is_empty() && !overridden)
    {
        if is_dir(Path::new(root)) {
            return AppDir {
                path: Path::new(root).join(APP_DIR_NAME),
                source: Source::Project,
                ignored_root: None,
            };
        }
        ignored_root = Some(root.to_string());
    }
    // The rule is this app's: the nearest `.ctxloom` directory, not looking
    // at the temporary directory or above it. The walk is the shared crate's.
    // The temporary directory is known however it is spelled (Windows names
    // one directory by its 8.3 short name and its long one, `\\?\` or not):
    // each is compared as the host resolves it.
    let resolved = |dir: &Path| fs.canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let temp_root = resolved(&around.temp_root);
    // A git root without a `.ctxloom` ends the walk: `stop` is asked before
    // `is_root`, so a root that holds the project is still found.
    let nearest = project_dir::nearest_ancestor(
        &around.cwd,
        |dir| {
            resolved(dir) == temp_root
                || (project_dir::holds_entry(fs, dir, GIT_MARKER)
                    && !project_dir::holds_dir(fs, dir, APP_DIR_NAME))
        },
        |dir| {
            project_dir::holds_dir(fs, dir, APP_DIR_NAME)
                && resolved(&dir.join(APP_DIR_NAME)) != resolved(&around.home)
                && around
                    .user_home
                    .as_deref()
                    .is_none_or(|user| resolved(dir) != resolved(user))
        },
    );
    if let Some(root) = nearest {
        return AppDir {
            path: root.join(APP_DIR_NAME),
            source: Source::Project,
            ignored_root,
        };
    }
    AppDir {
        path: home_library(&around.home),
        source: Source::Home,
        ignored_root,
    }
}

/// Whether `dir`, or a directory above it, is a git root (a `.git` directory
/// or, in a worktree, file).
pub fn git_root_above(fs: &dyn Fs, dir: &Path) -> bool {
    dir.ancestors()
        .any(|d| project_dir::holds_entry(fs, d, GIT_MARKER))
}

/// The layered config files of one app dir.
pub struct ConfigFilesFs {
    fs: Arc<dyn Fs>,
    app_dir: AppDir,
    home: PathBuf,
    /// The user's own home, which a secret file's `~/` names.
    user_home: Option<PathBuf>,
}

impl ConfigFilesFs {
    /// The config files of `app_dir`, with the home's under them.
    pub fn new(fs: Arc<dyn Fs>, app_dir: AppDir, home: &Path) -> ConfigFilesFs {
        ConfigFilesFs {
            fs,
            app_dir,
            home: home.to_path_buf(),
            user_home: None,
        }
    }

    /// The same files, `~/` in a secret file's path naming `user_home`.
    #[must_use]
    pub fn with_user_home(self, user_home: &Path) -> ConfigFilesFs {
        ConfigFilesFs {
            user_home: Some(user_home.to_path_buf()),
            ..self
        }
    }

    /// Where the secret file written `path` is: absolute, or `~/` under the
    /// user's home. Nothing else: a relative path has no fixed meaning.
    fn secret_path(&self, path: &str) -> Result<PathBuf, ConfigFileError> {
        if let Some(rest) = path.strip_prefix("~/") {
            return match &self.user_home {
                Some(home) if !rest.is_empty() => Ok(home.join(rest)),
                Some(_) => Err(ConfigFileError::SecretFileNotAbsolute {
                    path: path.to_string(),
                }),
                None => Err(ConfigFileError::SecretFileNoHome {
                    path: path.to_string(),
                }),
            };
        }
        match path.starts_with('/') || Path::new(path).is_absolute() {
            true => Ok(PathBuf::from(path)),
            false => Err(ConfigFileError::SecretFileNotAbsolute {
                path: path.to_string(),
            }),
        }
    }

    pub fn app_dir_found(&self) -> &AppDir {
        &self.app_dir
    }

    /// `scope`'s config file: the home's, or the project's (the home's again
    /// with no project).
    fn layer_file(&self, scope: Scope) -> PathBuf {
        match scope {
            Scope::Home => home_library(&self.home).join(CONFIG_FILE_NAME),
            Scope::Project => self.app_dir.path.join(CONFIG_FILE_NAME),
        }
    }

    /// Where the file `path` is read: the home library's config, where the library does not hold
    /// it yet and the home's root still does (the layout before the library), is read from the
    /// root. A write always lands in the library, so from then on the library's file is the home's.
    fn readable(&self, path: PathBuf) -> PathBuf {
        let library_config = home_library(&self.home).join(CONFIG_FILE_NAME);
        let old = self.home.join(CONFIG_FILE_NAME);
        if path == library_config
            && self.fs.metadata(&path).is_err()
            && self.fs.metadata(&old).is_ok()
        {
            return old;
        }
        path
    }

    /// The file's text, or none where it is not there.
    fn read_layer(&self, path: &Path) -> Result<Option<LayerText>, Failure> {
        let shown = path.display().to_string();
        match self.fs.read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => Ok(Some(LayerText { path: shown, text })),
                Err(_) => Err(Box::new(ConfigFileError::NotText { path: shown })),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Box::new(ConfigFileError::Read {
                path: shown,
                detail: e.to_string(),
            })),
        }
    }
}

impl ConfigFiles for ConfigFilesFs {
    fn source(&self) -> Source {
        self.app_dir.source
    }

    fn app_dir(&self) -> String {
        self.app_dir.path.display().to_string()
    }

    fn ignored_root(&self) -> Option<String> {
        self.app_dir.ignored_root.clone()
    }

    fn layer(&self, scope: Scope) -> Result<Option<LayerText>, Failure> {
        self.read_layer(&self.readable(self.layer_file(scope)))
    }

    fn layer_path(&self, scope: Scope) -> String {
        self.layer_file(scope).display().to_string()
    }

    fn write_layer(&self, scope: Scope, text: &str) -> Result<(), Failure> {
        let path = self.layer_file(scope);
        write_file(
            &*self.fs,
            &path,
            text.as_bytes(),
            Perms::KeepOr(Mode::from_bits(0o644)),
        )
    }

    fn project_dotenv(&self, read: bool) -> ProjectDotenvText {
        let Some(root) = self
            .app_dir
            .path
            .parent()
            .filter(|_| self.app_dir.source == Source::Project)
        else {
            return ProjectDotenvText::Absent;
        };
        dotenv_of(&*self.fs, root, read)
    }

    fn secret_file(&self, path: &str) -> Result<Option<String>, Failure> {
        let at = self
            .secret_path(path)
            .map_err(|e| -> Failure { Box::new(e) })?;
        let shown = path.to_string();
        // A link is followed (a mounted secret is one); only a regular file
        // of at most the cap is read.
        let meta = match self.fs.metadata(&at) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(Box::new(ConfigFileError::SecretFileRead {
                    path: shown,
                    detail: e.to_string(),
                }))
            }
        };
        if meta.kind != Kind::File {
            return Err(Box::new(ConfigFileError::SecretFileRead {
                path: shown,
                detail: "not a regular file".to_string(),
            }));
        }
        if meta.len > SECRET_FILE_MAX_BYTES {
            return Err(Box::new(ConfigFileError::SecretFileTooLarge {
                path: shown,
            }));
        }
        match self.fs.read(&at) {
            Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| -> Failure {
                Box::new(ConfigFileError::SecretFileNotText { path: shown })
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Box::new(ConfigFileError::SecretFileRead {
                path: shown,
                detail: e.to_string(),
            })),
        }
    }

    fn project_layer_path(&self) -> Option<String> {
        let home = home_library(&self.home).join(CONFIG_FILE_NAME);
        let project = self.app_dir.path.join(CONFIG_FILE_NAME);
        (self.app_dir.source == Source::Project && project != home)
            .then(|| project.display().to_string())
    }

    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        refuse_old_layout(self.fs.as_ref(), &self.home)?;
        let home = home_library(&self.home).join(CONFIG_FILE_NAME);
        let mut paths = vec![home.clone()];
        let project = self.app_dir.path.join(CONFIG_FILE_NAME);
        if self.app_dir.source == Source::Project && project != home {
            paths.push(project);
        }
        let mut layers = Vec::new();
        for path in paths {
            layers.extend(self.read_layer(&self.readable(path))?);
        }
        Ok(layers)
    }
}

/// A secret file read at most: a token is a line; a larger file is not one.
const SECRET_FILE_MAX_BYTES: u64 = 64 * 1024;

/// The name of the project's environment file.
const DOTENV_NAME: &str = ".env";

/// The `.env` read at most: a larger file is not read.
const DOTENV_MAX_BYTES: u64 = 64 * 1024;

/// The root a linked git worktree belongs to: its `.git` is a FILE naming the
/// worktree's git directory (`gitdir: <path>`), whose `commondir` names the
/// repository's, the primary checkout's `.git`; the primary's root is its
/// parent. None where `root` is not a linked worktree, or the chain does not read.
fn primary_root(fs: &dyn Fs, root: &Path) -> Option<PathBuf> {
    let marker = root.join(GIT_MARKER);
    if fs.metadata(&marker).ok()?.kind != Kind::File {
        return None;
    }
    let text = fs.read_to_string(&marker).ok()?;
    let git_dir = text.trim().strip_prefix("gitdir:")?.trim();
    let git_dir = if Path::new(git_dir).is_absolute() {
        PathBuf::from(git_dir)
    } else {
        root.join(git_dir)
    };
    let common = fs.read_to_string(&git_dir.join("commondir")).ok()?;
    let common = git_dir.join(common.trim());
    let common = fs.canonicalize(&common).ok()?;
    common.parent().map(Path::to_path_buf)
}

/// Where the `.env` of the project at `root` is: the file at its root, or,
/// for a linked git worktree, the primary checkout's. Only a regular file of
/// at most 64 KiB that is a link only to a file inside the project root.
/// Nothing is opened: this is metadata alone.
fn dotenv_file(fs: &dyn Fs, root: &Path) -> Option<PathBuf> {
    let usable = |dir: &Path| -> Option<PathBuf> {
        let file = dir.join(DOTENV_NAME);
        let real = fs.canonicalize(&file).ok()?;
        let inside = fs
            .canonicalize(dir)
            .ok()
            .is_some_and(|d| real.starts_with(d));
        let meta = fs.metadata(&file).ok()?;
        (inside && meta.kind == Kind::File && meta.len <= DOTENV_MAX_BYTES).then_some(file)
    };
    // The live project's own file; a worktree of it reads the primary's, never
    // a copy of it.
    primary_root(fs, root)
        .and_then(|primary| usable(&primary))
        .or_else(|| usable(root))
}

/// The `.env` of the project at `root`, READ ONLY: its text when `read`, of
/// text only; else (the project is not trusted) that there is one, opened by
/// no one.
fn dotenv_of(fs: &dyn Fs, root: &Path, read: bool) -> ProjectDotenvText {
    let Some(file) = dotenv_file(fs, root) else {
        return ProjectDotenvText::Absent;
    };
    if !read {
        return ProjectDotenvText::Withheld;
    }
    fs.read(&file)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map_or(ProjectDotenvText::Absent, ProjectDotenvText::Text)
}

/// The `.ctxloom` of a new project: under the working directory.
pub struct ScaffoldFs {
    fs: Arc<dyn Fs>,
    app_dir: PathBuf,
}

impl ScaffoldFs {
    /// The scaffold of the project at `cwd`, on `fs`.
    pub fn new(fs: Arc<dyn Fs>, cwd: &Path) -> ScaffoldFs {
        ScaffoldFs {
            fs,
            app_dir: cwd.join(APP_DIR_NAME),
        }
    }
}

/// A file written whole, atomically, its directory made.
fn write_file(fs: &dyn Fs, path: &Path, bytes: &[u8], perms: Perms) -> Result<(), Failure> {
    let failure = |e: &io::Error| -> Failure {
        Box::new(ConfigFileError::Write {
            path: path.display().to_string(),
            detail: e.to_string(),
        })
    };
    if let Some(parent) = path.parent() {
        fs.create_dir_all(parent, Mode::from_bits(0o755))
            .map_err(|e| failure(&e))?;
    }
    fs.write_atomic(path, bytes, perms).map_err(|e| failure(&e))
}

impl ScaffoldFs {
    /// `rel` below the app dir, or why it is not a path below it.
    fn below(&self, rel: &str) -> Result<PathBuf, Failure> {
        if !ctxloom_ports::is_plain_relative(rel) || rel.contains('\0') {
            return Err(Box::new(ConfigFileError::Write {
                path: rel.to_string(),
                detail: "not a path below the project's .ctxloom".to_string(),
            }));
        }
        Ok(rel
            .split('/')
            .fold(self.app_dir.clone(), |p, part| p.join(part)))
    }
}

impl Scaffold for ScaffoldFs {
    fn app_dir(&self) -> String {
        self.app_dir.display().to_string()
    }

    fn exists(&self, rel: &str) -> Result<bool, Failure> {
        let path = self.below(rel)?;
        self.fs.exists(&path).map_err(|e| {
            Box::new(ConfigFileError::Read {
                path: path.display().to_string(),
                detail: e.to_string(),
            }) as Failure
        })
    }

    fn is_new(&self) -> Result<bool, Failure> {
        self.fs
            .exists(&self.app_dir)
            .map(|there| !there)
            .map_err(|e| {
                Box::new(ConfigFileError::Read {
                    path: self.app_dir.display().to_string(),
                    detail: e.to_string(),
                }) as Failure
            })
    }

    fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, Failure> {
        let path = self.below(rel)?;
        match self.fs.read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Box::new(ConfigFileError::Read {
                path: path.display().to_string(),
                detail: e.to_string(),
            })),
        }
    }

    fn write(&self, files: &[Put]) -> Result<(), Failure> {
        let targets: Vec<PathBuf> = files
            .iter()
            .map(|put| self.below(&put.path))
            .collect::<Result<_, _>>()?;
        for (put, path) in files.iter().zip(&targets) {
            let mode = Mode::from_bits(if put.executable { 0o755 } else { 0o644 });
            write_file(&*self.fs, path, &put.bytes, Perms::Exact(mode))?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
