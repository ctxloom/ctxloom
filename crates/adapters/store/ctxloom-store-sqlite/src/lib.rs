//! The user's ctxloom store (T14): angzarr-store-sqlite's [`SqliteStore`] at
//! `<home>/ctxloom.db`, ONE file for every project's streams (each
//! stream is rooted in its project's namespace, so nothing routes by file),
//! beside taskloom's per-project `state.db` and never the same file. All
//! file I/O goes through the `file-system` seam, so a test under a temporary
//! home touches nothing else.
//!
//! - [`Stores::open`] opens the store to write, making the app dir and the
//!   file (migrated if need be).
//! - The opening is `sqlite-store-opener`'s: this crate is the file name, the
//!   placement under the home and the [`ProjectStores`] port. A store from
//!   before the embedded store is refused ([`OpenError::PredatesEmbedded`]).
//! - The store is its owner's alone (owner ruling 2026-11-12): the opener
//!   sets its directory, ctxloom's home `<home>`, 0700 and the
//!   file, `-wal` and `-shm` 0600 on every open, to write or to read, so one
//!   another writer made open to others is made so on the store's next open.
//!   On Windows the seam sets no mode (ruling M8: the profile's ACL holds
//!   it). A mode that cannot be set fails the open ([`OpenError::Restrict`]),
//!   the store closed.
//! - A store is closed, never dropped, where its file matters after (ruling
//!   131): [`SqliteStore::close`] waits for the connection's close, so when
//!   it returns the file holds every commit with no log beside it. A store
//!   dropped instead is closed on the driver's thread whenever that runs,
//!   which a process that exits first never lets it do. [`SqliteStores`]
//!   closes a read's store it reopens to write, and [`SqliteStores::close`]
//!   the one it holds; whoever [`Stores::open`]s one closes it.

#![expect(
    clippy::disallowed_methods,
    reason = "the store adapter is the opener: its callers are the guarded sites (one writer)"
)]

mod carry;
mod error;
mod export;
mod generation;

use std::path::PathBuf;
use std::sync::Arc;

use angzarr_embedded::angzarr_store_sqlite::connect::{Backer, Settings};
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::StoreError;
use file_system::Fs;
use ports::Project;
use session_ports::ProjectStores;
use sqlite_store_opener::Opener;

/// The transfer's own catalog, whose errors an export reports under their codes.
pub use angzarr_store_transfer::EN_US as TRANSFER_EN_US;
pub use carry::{Carried, Rewrite, RewriteRefused, Stamp};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{CarryError, ExportError, StoreOpenError, EN_US};
pub use export::{holds_type, Exported, EXPORT_FILE_NAME};
pub use generation::{judge, Generation};
pub use sqlite_store_opener::OpenError;
pub use sqlite_store_opener::EN_US as OPENER_EN_US;

/// The store's file name: beside taskloom's `state.db`, never the same file.
pub const FILE_NAME: &str = "ctxloom.db";

/// The settings every open of the store is made with: the store's defaults, and a backer, so a
/// store with a migration pending is backed up first rather than refused. Its time is the
/// runtime's timer, and its filesystem the operating system's: the opener opens the file at
/// its real path, and the backup is made beside it at one.
fn backed_up() -> Settings {
    let fs = match std::env::current_dir() {
        Ok(cwd) => file_system::Os::new(os::host(), &cwd),
        Err(why) => Ok(file_system::Os::without_cwd(os::host(), why)),
    }
    .unwrap_or_else(|why| file_system::Os::without_cwd(os::host(), why));
    Settings {
        backer: Some(Backer {
            time: Arc::new(angzarr_embedded_host::TokioTime::new()),
            fs: Arc::new(fs),
        }),
        ..Settings::default()
    }
}

/// The ctxloom store under one home.
pub struct Stores {
    fs: Arc<dyn Fs>,
    opener: Opener,
    home: PathBuf,
    /// The id a project's directory is named by (`session_ports::ProjectDirs`).
    dirs: Arc<dyn session_ports::ProjectDirs>,
    /// How an old store is carried when it is opened; none, and an old store is refused.
    carry: Option<Rewrite>,
    /// How a kept store is stamped; none, the time.
    stamp: Option<Stamp>,
}

impl Stores {
    /// The store under `home`, on `fs`; not opened yet.
    pub fn new(fs: Arc<dyn Fs>, home: impl Into<PathBuf>) -> Stores {
        Stores {
            opener: Opener::new(Arc::clone(&fs), FILE_NAME).with_settings(backed_up()),
            fs,
            home: home.into(),
            dirs: Arc::new(session_ports::SameDirs),
            carry: None,
            stamp: None,
        }
    }

    /// The same, a project's directory named as `dirs` names it: a project
    /// whose directories moved to its harp is listed there, never again at
    /// its old id.
    pub fn with_dirs(self, dirs: Arc<dyn session_ports::ProjectDirs>) -> Stores {
        Stores { dirs, ..self }
    }

    /// Whether the store is at rest once its handle is closed: no `-wal`
    /// beside it, waited for up to `grace`. SQLite removes the log at the
    /// LAST close of the file, and every read unit opens a connection of its
    /// own that is dropped, not closed, so a read that ended just before the
    /// handle's close leaves the last close to that connection's driver
    /// thread: a process that exits first leaves the log behind. A caller
    /// about to exit waits here for that close. The wait ends the moment the
    /// log is gone; `false` is a log still there after `grace`.
    pub fn at_rest(&self, grace: std::time::Duration) -> bool {
        let wal = self.path().with_extension("db-wal");
        let until = std::time::Instant::now() + grace;
        loop {
            // A log that cannot be looked for is not waited on.
            if !self.fs.exists(&wal).unwrap_or(false) {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Why the store would not come to rest, as log lines: the log's size,
    /// the connections still open to the file (known on Linux, from every
    /// process's open files; else said unknown), and what a fresh connection
    /// did when it was opened and closed on the file, which is where SQLite
    /// checkpoints the log and removes it when that connection is the last.
    /// It changes nothing a closed store needs: a log that goes by it was
    /// only waiting for a last closer.
    pub async fn why_not_at_rest(&self) -> Vec<String> {
        let wal = self.path().with_extension("db-wal");
        let size = match self.fs.metadata(&wal) {
            Ok(meta) => format!("{} bytes", meta.len),
            Err(err) => format!("not readable: {err}"),
        };
        let mut lines = vec![format!("the log is {size}")];
        lines.push(self.open_connections());
        lines.push(match self.checkpoint_attempt().await {
            Ok(()) if self.fs.exists(&wal).unwrap_or(false) => {
                "a fresh connection opened and closed on the file, and the log is still there: \
                 another connection holds the file"
                    .to_string()
            }
            Ok(()) => {
                "a fresh connection opened and closed on the file took the log away".to_string()
            }
            Err(err) => format!("a fresh connection could not open and close the file: {err}"),
        });
        lines
    }

    /// A fresh writing connection opened and closed: the last close of the
    /// file checkpoints the log into it and removes it.
    async fn checkpoint_attempt(&self) -> Result<(), String> {
        let store = self.open().await.map_err(|err| format!("open: {err}"))?;
        store.close().await.map_err(|err| format!("close: {err}"))
    }

    /// The processes with the database file open, and how many descriptors
    /// each holds on it (one per connection).
    fn open_connections(&self) -> String {
        let Some(holders) = self.holders_known() else {
            return "the connections open to the file are not known on this platform".to_string();
        };
        if holders.is_empty() {
            "no process has the file open".to_string()
        } else {
            format!("open to the file: {}", holders.join(", "))
        }
    }

    /// The processes with the database open, as `pid N holds M`: none where no process does,
    /// or where the platform does not say (then the export proceeds on its copy alone).
    pub(crate) fn holders(&self) -> Vec<String> {
        self.holders_known().unwrap_or_default()
    }

    /// As [`Stores::holders`], `None` where the platform does not say.
    fn holders_known(&self) -> Option<Vec<String>> {
        let db = self.path();
        let processes = self.fs.read_dir(std::path::Path::new("/proc")).ok()?;
        let mut holders = Vec::new();
        for process in processes {
            let Some(pid) = process
                .name
                .to_str()
                .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
            else {
                continue;
            };
            let dir = std::path::Path::new("/proc").join(pid).join("fd");
            let Ok(fds) = self.fs.read_dir(&dir) else {
                continue;
            };
            let held = fds
                .iter()
                .filter(|fd| {
                    self.fs
                        .read_link(&dir.join(&fd.name))
                        .is_ok_and(|to| to == db)
                })
                .count();
            if held > 0 {
                holders.push(format!("pid {pid} holds {held}"));
            }
        }
        Some(holders)
    }

    /// A store of the previous generation, before anything opens it: carried when a carry is
    /// configured, else refused, untouched ([`StoreOpenError::PreviousGeneration`]). A current
    /// store, or none, costs a read of its header and nothing more.
    async fn ensure_current(&self) -> Result<(), StoreOpenError> {
        match &self.carry {
            Some(_) => self.carry().await.map(drop).map_err(StoreOpenError::Carry),
            None => match self.previous_level().await.map_err(StoreOpenError::Carry)? {
                Some(level) => Err(StoreOpenError::PreviousGeneration {
                    path: self.path().display().to_string(),
                    level,
                }),
                None => Ok(()),
            },
        }
    }

    /// The project's id checked as one plain name, so it names no path
    /// outside the projects directory.
    pub fn check_project(&self, project: &str) -> Result<(), StoreOpenError> {
        project_dir::check_id(project).map_err(StoreOpenError::UnsafeProject)
    }

    /// `<home>/projects/<project>`, the project's id checked as one plain name.
    fn project_dir(&self, project: &str) -> Result<PathBuf, project_dir::ProjectDirError> {
        project_dir::check_id(project)?;
        Ok(self.home.join("projects").join(project))
    }

    /// Where the one database is: `<home>/ctxloom.db`.
    pub fn path(&self) -> PathBuf {
        self.opener.file_in(&self.home)
    }

    /// The store, read-only: `None` where there is no database, and nothing
    /// is made. A store from before the embedded store is refused.
    pub async fn open_existing(&self) -> Result<Option<SqliteStore>, StoreError> {
        self.ensure_current()
            .await
            .map_err(StoreOpenError::into_store_error)?;
        self.opener
            .open_existing(&self.path())
            .await
            .map(|connections| connections.map(SqliteStore::over))
            .map_err(OpenError::into_store_error)
    }

    /// `project`'s directory under the home's projects, made if need be: the
    /// directory a project is listed by (taskloom's registry finds every
    /// project there, and keeps its `state.db` in it). ctxloom keeps nothing
    /// in it; a write for a project makes it, as the project's own store
    /// once did.
    pub fn list_project(&self, project: &str) -> Result<(), StoreOpenError> {
        let dir = self
            .project_dir(&self.dirs.dir_of(project))
            .map_err(StoreOpenError::UnsafeProject)?;
        self.fs
            .create_dir_all(&dir, os::Mode::from_bits(0o755))
            .map_err(|error| StoreOpenError::ProjectDirUnmade {
                path: dir.display().to_string(),
                detail: error.to_string(),
            })
    }

    /// The store, opened to write for `project`: the project listed
    /// ([`Stores::list_project`]), then [`Stores::open`].
    pub async fn open_for(&self, project: &str) -> Result<SqliteStore, StoreOpenError> {
        self.list_project(project)?;
        self.open().await
    }

    /// The store, opened to write: the app dir and file made and migrated if
    /// need be. A store from before the embedded store is refused.
    pub async fn open(&self) -> Result<SqliteStore, StoreOpenError> {
        self.ensure_current().await?;
        self.opener
            .open_for_write(&self.path())
            .await
            .map(SqliteStore::over)
            .map_err(StoreOpenError::Open)
    }
}

/// The one SQLite store, held once opened, behind the [`ProjectStores`]
/// port: every project's streams are in it.
///
/// [`SqliteStores::open`] opens it to write, making the app dir and file
/// (migrated if need be); [`SqliteStores::open_existing`] opens it read-only
/// and never creates it, finding no store where there is no file. A store
/// held to write serves a read. A store held read-only is closed before it is
/// reopened to write, and [`SqliteStores::close`] closes the one held (ruling
/// 131). Either refuses a project that has a store of its own (T17).
pub struct SqliteStores {
    stores: Stores,
    held: Option<Held>,
}

/// The store held open.
struct Held {
    /// Opened to write (created and migrated if need be), not read-only.
    writable: bool,
    store: SqliteStore,
}

impl SqliteStores {
    /// The store under `home`, on `fs`; not opened yet.
    pub fn new(fs: Arc<dyn Fs>, home: impl Into<PathBuf>) -> SqliteStores {
        SqliteStores {
            stores: Stores::new(fs, home),
            held: None,
        }
    }

    /// Close the store held, if any, and wait for it (ruling 131): when this
    /// returns its file holds every commit, with no log beside it (a write's
    /// close is the last read-write one, which checkpoints the log and
    /// removes it; a read's connection is read-only, which SQLite never lets
    /// remove an empty log). Nothing is held after; a later open opens anew.
    pub async fn close(&mut self) -> Result<(), StoreError> {
        match self.held.take() {
            Some(held) => held.store.close().await,
            None => Ok(()),
        }
    }

    /// `project` refused if its id is not one plain name, as the port's
    /// error.
    fn admit(&self, project: &Project) -> Result<(), StoreError> {
        self.stores
            .check_project(&project.id)
            .map_err(StoreOpenError::into_store_error)
    }
}

impl ProjectStores for SqliteStores {
    type Store = SqliteStore;

    /// The one store, opened to write: the app dir and file made and
    /// migrated if need be. Held after; one held read-only is closed first.
    async fn open(&mut self, project: &Project) -> Result<&SqliteStore, StoreError> {
        self.admit(project)?;
        self.stores
            .list_project(&project.id)
            .map_err(StoreOpenError::into_store_error)?;
        match self.held.take() {
            Some(held) if held.writable => return Ok(&self.held.insert(held).store),
            Some(read) => read.store.close().await?,
            None => {}
        }
        let store = self
            .stores
            .open()
            .await
            .map_err(StoreOpenError::into_store_error)?;
        Ok(&self
            .held
            .insert(Held {
                writable: true,
                store,
            })
            .store)
    }

    /// The one store, held or opened read-only; `None` if there is no file,
    /// and nothing is made.
    async fn open_existing(
        &mut self,
        project: &Project,
    ) -> Result<Option<&SqliteStore>, StoreError> {
        self.admit(project)?;
        if let Some(held) = self.held.take() {
            return Ok(Some(&self.held.insert(held).store));
        }
        let Some(store) = self.stores.open_existing().await? else {
            return Ok(None);
        };
        Ok(Some(
            &self
                .held
                .insert(Held {
                    writable: false,
                    store,
                })
                .store,
        ))
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
