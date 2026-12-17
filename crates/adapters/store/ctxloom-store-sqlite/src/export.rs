//! The store's export (`ctxloom store export`): every row of the one store as JSONL, written by
//! angzarr-store-transfer at the angzarr rev that wrote the store, so a build of a later
//! generation can import it (`angzarr-store-transfer`'s generation steps lift the format; what
//! the stored payloads are is that build's to read).
//!
//! - **The source is never touched.** The export reads a COPY of the store's file, log and
//!   shared memory, made in a scratch directory beside it, because opening a store migrates it
//!   and the transfer wants the build's own ledger (a store from an earlier migration level is
//!   migrated to this build's, on the copy). The scratch directory is removed once the export
//!   is written or has failed; the source and what sits beside it are as they were.
//! - **At rest only.** A store another process has open (the daemon, the one writer) is
//!   refused ([`ExportError::Held`]): a copy of a file a writer is changing is not a snapshot.
//! - **Never over a file.** The target is made new (`O_EXCL` for the partial, a no-replace
//!   rename into place), so an existing target, however it came there, is refused and left as
//!   it was; a failed export leaves no partial file.
//! - **Beside the store by default**, under [`EXPORT_FILE_NAME`], the name a later build looks
//!   for.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use file_system::Open;
use os::Mode;

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;

use crate::{judge, ExportError, Generation, Stores, FILE_NAME};

/// What the export is called when no target is named, beside the store (`<home>/ctxloom.db`):
/// `<home>/ctxloom.db.export.jsonl`. A build of a later generation finds an old store's export
/// here.
pub const EXPORT_FILE_NAME: &str = "ctxloom.db.export.jsonl";

/// The descriptors of every message a store of this build holds (`build.rs`): what the export
/// expands each stored `Any` through.
pub(crate) const DESCRIPTORS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/angzarr.descriptors"));

/// Whether a message of `full_name` (`ctxloom.sessions.v1.RecordEnd`) is one a store of this build
/// can hold: a command, fact, event, snapshot or refusal of a domain it runs. A name an earlier
/// build wrote under a package the message has since left is none.
pub fn holds_type(full_name: &str) -> bool {
    static POOL: std::sync::OnceLock<Option<angzarr_store_transfer::DescriptorPool>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| angzarr_store_transfer::descriptor_pool(&[DESCRIPTORS]).ok())
        .as_ref()
        .is_some_and(|pool| pool.get_message_by_name(full_name).is_some())
}

/// What was exported.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Exported {
    /// Where the export is.
    pub path: PathBuf,
    /// The records between the header and the end, as the end record counts them.
    pub records: u64,
}

impl Stores {
    /// Where an export is written when none is named: beside the store.
    pub fn export_path(&self) -> PathBuf {
        self.home.join(EXPORT_FILE_NAME)
    }

    /// Export the store to `target` (beside the store, under [`EXPORT_FILE_NAME`], when none is
    /// named): refused where the store is held, absent, or `target` is there already. The store
    /// itself is never opened or written; a copy of it is exported.
    pub async fn export(&self, target: Option<&Path>) -> Result<Exported, ExportError> {
        let source = self.path();
        let shown = source.display().to_string();
        if !self.fs.exists(&source).unwrap_or(false) {
            return Err(ExportError::NoStore { path: shown });
        }
        let holders = self.holders();
        if !holders.is_empty() {
            return Err(ExportError::Held {
                path: shown,
                holders: holders.join(", "),
            });
        }
        let target = target.map_or_else(|| self.export_path(), Path::to_path_buf);
        if self.fs.exists(&target).unwrap_or(false) {
            return Err(ExportError::TargetExists {
                path: target.display().to_string(),
            });
        }
        let scratch = self
            .fs
            .make_temp_dir(&self.home, "export-scratch-")
            .map_err(|error| copy_failed(&self.home, &error))?;
        let done = self.export_via(&scratch, &source, &target).await;
        // The scratch holds copies only; the source is beside it, untouched.
        let _ = self.fs.remove_dir_all(&scratch);
        done
    }

    async fn export_via(
        &self,
        scratch: &Path,
        source: &Path,
        target: &Path,
    ) -> Result<Exported, ExportError> {
        let copy = scratch.join(FILE_NAME);
        self.copy_of_store(source, &copy)?;
        let judged = self
            .fs
            .real_path(&copy)
            .map_err(|error| copy_failed(&copy, &error))?;
        if let Generation::Previous { level } = judge(&judged).await.map_err(ExportError::Probe)? {
            return Err(ExportError::PreviousGeneration {
                path: source.display().to_string(),
                level,
            });
        }
        let store = SqliteStore::over(
            self.opener
                .open_for_write(&copy)
                .await
                .map_err(ExportError::Open)?,
        );
        let pool = angzarr_store_transfer::descriptor_pool(&[DESCRIPTORS])
            .map_err(ExportError::Transfer)?;
        let mut bytes = Vec::new();
        let exported = angzarr_store_transfer::export(&store, &pool, &mut bytes).await;
        // The copy is the export's own and is removed after: a close that fails changes no byte
        // already exported, so the failure is not the export's.
        drop(store.close().await);
        let end = exported.map_err(ExportError::Transfer)?;
        self.put(scratch, target, &bytes)?;
        Ok(Exported {
            path: target.to_path_buf(),
            records: end.records.0,
        })
    }

    /// The store's file and the log and shared memory beside it, copied to `copy` and beside it.
    pub(crate) fn copy_of_store(&self, source: &Path, copy: &Path) -> Result<(), ExportError> {
        for suffix in ["", "-wal", "-shm"] {
            let (from, to) = (suffixed(source, suffix), suffixed(copy, suffix));
            if suffix.is_empty() || self.fs.exists(&from).unwrap_or(false) {
                self.copy_file(&from, &to)?;
            }
        }
        Ok(())
    }

    fn copy_file(&self, from: &Path, to: &Path) -> Result<(), ExportError> {
        let copied = (|| -> io::Result<()> {
            let mut input = self.fs.open(from, Open::Read)?;
            let mut output = self.fs.open(to, Open::CreateNew(Mode::PRIVATE_FILE))?;
            io::copy(&mut input, &mut output)?;
            output.flush()
        })();
        copied.map_err(|error| copy_failed(to, &error))
    }

    /// `bytes` as `target`, new: written to a partial beside it, then renamed into place only
    /// if nothing is there.
    fn put(&self, scratch: &Path, target: &Path, bytes: &[u8]) -> Result<(), ExportError> {
        let failed = |error: io::Error| ExportError::Write {
            path: target.display().to_string(),
            detail: error.to_string(),
        };
        let partial = scratch.join("export.partial");
        let mut out = self
            .fs
            .open(&partial, Open::CreateNew(Mode::PRIVATE_FILE))
            .map_err(failed)?;
        out.write_all(bytes).map_err(failed)?;
        self.fs.sync_file(&out, &partial).map_err(failed)?;
        drop(out);
        self.fs
            .rename_noreplace(&partial, target)
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => ExportError::TargetExists {
                    path: target.display().to_string(),
                },
                _ => failed(error),
            })
    }
}

/// `path` with `suffix` on its file name.
fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn copy_failed(path: &Path, error: &io::Error) -> ExportError {
    ExportError::Copy {
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}

#[cfg(test)]
#[path = "export.test.rs"]
mod tests;
