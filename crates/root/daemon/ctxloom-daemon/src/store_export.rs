//! `ExportStore` (ONE WRITER): the user's store written BY THE DAEMON, which
//! alone opens it, to a new directory that a build of another proto
//! generation imports (owner ruling D1, 2026-12-11: the old build exports,
//! the new build imports into a fresh store and compares digests). It reads
//! the store and writes nothing to it, so it is in every build.
//!
//! The directory holds four files, the manifest written last, so a
//! directory with no manifest is no export:
//!
//! - `store.jsonl`: every row, angzarr-store-transfer's `export`;
//! - `digest.jsonl`: every stream of each registered aggregate folded as the
//!   kernel loads it (`Kernel::fold_digest`), `write_digest`'s lines;
//! - `descriptors.binpb`: the `FileDescriptorSet` the stored messages are
//!   read through;
//! - `manifest.json`: every other file by name, with its size and SHA-256,
//!   the ledger and the counts.
//!
//! Refused, nothing left behind (the files are staged in a directory of
//! their own beside the target and renamed onto it only once all are
//! written): a target that exists, a store whose migration ledger is not
//! this build's (judged FIRST, before anything is made), a pending outbox
//! entry (deliver it first), a row the transfer cannot carry, and a digest
//! that does not describe the rows exported (a stream written between the
//! two reads, or one no registered aggregate folds).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::{Export, Migrations};
use angzarr_embedded::{ListStreams, Processed, Store};
use angzarr_store_transfer::record::{DigestLine, End};
use angzarr_store_transfer::ExportError;
use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_api::{Answer, ApiError, StoreExports};
use daemon_proto::v1;
use file_system::Fs;

use crate::SharedCore;

/// The export's directory, when the caller names none: the store's own
/// path with this after it (`ctxloom.db.export`), beside the store.
const DEFAULT_DIR_SUFFIX: &str = ".export";

/// Where an export of the store at `store` goes when the caller names
/// nowhere: beside it, `ctxloom.db.export`.
pub(crate) fn default_dir(store: &Path) -> PathBuf {
    let mut dir = store.as_os_str().to_owned();
    dir.push(DEFAULT_DIR_SUFFIX);
    PathBuf::from(dir)
}

/// What an export wrote.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Exported {
    /// The directory the export is in.
    pub(crate) path: PathBuf,
    /// Its files, by name, the manifest last.
    pub(crate) files: Vec<String>,
    /// The rows between the JSONL's header and its end.
    pub(crate) records: u64,
    /// The streams the JSONL holds.
    pub(crate) streams: u64,
    /// The streams the digest holds.
    pub(crate) digested: u64,
}

/// Why an export was refused. Nothing is left behind when it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StoreExportError {
    /// The directory named is not absolute: it would be the daemon's
    /// directory's, not the caller's.
    NotAbsolute { path: String },
    /// Something is at the target already: an export never writes into or
    /// over it.
    Exists { path: String },
    /// angzarr's transfer refused the store (its ledger, a pending outbox
    /// entry, a row it cannot carry): said in its own code.
    Transfer(ExportError),
    /// An aggregate's streams could not be folded for the digest.
    Fold { domain: String, detail: String },
    /// A stream's head as folded differs from its head as exported: it was
    /// written between the two reads.
    Moved {
        stream: String,
        exported: u64,
        digested: u64,
    },
    /// A stream the export holds pages of that no aggregate folded, or one
    /// folded that the export does not hold: the crossing cannot check it.
    Undigested { stream: String },
    /// A file of the export could not be written or the directory placed.
    Io { path: String, detail: String },
}

impl fmt::Display for StoreExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StoreExportError {
    fn code(&self) -> &str {
        match self {
            StoreExportError::NotAbsolute { .. } => code!("store-export-not-absolute"),
            StoreExportError::Exists { .. } => code!("store-export-exists"),
            StoreExportError::Transfer(cause) => cause.code(),
            StoreExportError::Fold { .. } => code!("store-export-fold"),
            StoreExportError::Moved { .. } => code!("store-export-moved"),
            StoreExportError::Undigested { .. } => code!("store-export-undigested"),
            StoreExportError::Io { .. } => code!("store-export-io"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StoreExportError::NotAbsolute { path } | StoreExportError::Exists { path } => {
                vec![("path", path.as_str().into())]
            }
            StoreExportError::Transfer(cause) => cause.args(),
            StoreExportError::Fold { domain, detail } => vec![
                ("domain", domain.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            StoreExportError::Moved {
                stream,
                exported,
                digested,
            } => vec![
                ("stream", stream.as_str().into()),
                ("exported", Arg::from(*exported)),
                ("digested", Arg::from(*digested)),
            ],
            StoreExportError::Undigested { stream } => vec![("stream", stream.as_str().into())],
            StoreExportError::Io { path, detail } => vec![
                ("path", path.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
        }
    }
}

impl From<ExportError> for StoreExportError {
    fn from(cause: ExportError) -> StoreExportError {
        StoreExportError::Transfer(cause)
    }
}

/// One value of each of this module's own refusals (a transfer's are
/// angzarr-store-transfer's samples), for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let path = || "/home/u/out/export".to_string();
    let stream = || "sessions::5f0c7a52-1111-5111-8111-000000000001".to_string();
    vec![
        Box::new(StoreExportError::NotAbsolute {
            path: "out/export".to_string(),
        }),
        Box::new(StoreExportError::Exists { path: path() }),
        Box::new(StoreExportError::Fold {
            domain: "sessions".to_string(),
            detail: "a stored event does not decode".to_string(),
        }),
        Box::new(StoreExportError::Moved {
            stream: stream(),
            exported: 3,
            digested: 4,
        }),
        Box::new(StoreExportError::Undigested { stream: stream() }),
        Box::new(StoreExportError::Io {
            path: path(),
            detail: "no space left on device".to_string(),
        }),
    ]
}

/// `ExportStore` where the daemon stands: its core (the store and the kernel
/// that folds it), the filesystem it writes the export on, and where an
/// export goes when the caller names nowhere.
pub(crate) struct StoreExporter<S>
where
    S: Store + Processed + ListStreams + Send + Sync,
{
    pub(crate) core: SharedCore<S>,
    pub(crate) fs: Arc<dyn Fs>,
    pub(crate) default_dir: PathBuf,
}

impl<S> StoreExports for StoreExporter<S>
where
    S: Store + Processed + ListStreams + Export + Migrations + Send + Sync + 'static,
{
    fn export(&self, request: v1::ExportStoreRequest) -> Answer<'_, v1::ExportStoreResponse> {
        Box::pin(async move {
            let target = match request.path.as_str() {
                "" => self.default_dir.clone(),
                named if Path::new(named).is_absolute() => PathBuf::from(named),
                named => {
                    return Err(ApiError::diagnosed(&StoreExportError::NotAbsolute {
                        path: named.to_string(),
                    }))
                }
            };
            let exported = export_to(&self.core, self.fs.as_ref(), &target)
                .await
                .map_err(|e| ApiError::diagnosed(&e))?;
            Ok(v1::ExportStoreResponse {
                path: exported.path.display().to_string(),
                files: exported.files,
                records: exported.records,
                streams: exported.streams,
                digested: exported.digested,
            })
        })
    }
}

/// Export `core`'s store to the new directory `target` on `fs`.
pub(crate) async fn export_to<S>(
    core: &SharedCore<S>,
    fs: &dyn Fs,
    target: &Path,
) -> Result<Exported, StoreExportError>
where
    S: Store + Processed + ListStreams + Export + Migrations + Send + Sync + 'static,
{
    let _ = (core, fs, target);
    todo!("the store's export")
}

/// That the digest describes exactly the rows exported: every stream the
/// export holds pages of is digested at the head it was exported at, and
/// every digested stream is one the export holds.
pub(crate) fn agree(end: &End, digest: &[DigestLine]) -> Result<(), StoreExportError> {
    let _ = (end, digest);
    todo!("the digest's agreement with the export")
}

#[cfg(test)]
#[path = "store_export.test.rs"]
mod tests;
