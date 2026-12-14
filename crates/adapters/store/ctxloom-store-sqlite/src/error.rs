//! Why the store could not be opened for a project: the project's id was
//! refused (the shared `project-dir` crate's check), or the opener failed
//! (`sqlite-store-opener`'s), each reported under its crate's code and
//! catalog; or the project still has a store of its own from before the one
//! store (T17), this crate's own.

use std::fmt;

use angzarr_embedded::angzarr_ports::{Arg as PortArg, Cause};
use angzarr_embedded::StoreError;
use coded_diagnostic::{code, Arg, Diagnostic};
use project_dir::ProjectDirError;
use sqlite_store_opener::OpenError;

#[derive(Debug)]
pub enum StoreOpenError {
    /// The project's id is not one plain name: no path was made from it.
    UnsafeProject(ProjectDirError),
    /// The opener refused or failed.
    Open(OpenError),
    /// The project's directory, which lists it, could not be made.
    ProjectDirUnmade { path: String, detail: String },
    /// The store is of the previous generation, and nothing here carries it: opened by this
    /// build it would be backed up and refused, so it is left as it is.
    PreviousGeneration { path: String, level: u64 },
    /// The previous generation's store could not be carried.
    Carry(CarryError),
}

/// Why the store could not be exported (`ctxloom store export`): it is held, there is none,
/// the target is taken, or the copy it is exported from could not be made, opened or written.
/// What the transfer refuses (a pending outbox, a payload no descriptor names) is the
/// transfer's own, under its code.
#[derive(Debug)]
pub enum ExportError {
    /// There is no store at `path`: nothing to export.
    NoStore { path: String },
    /// A process has the store open (the daemon's, the one writer): it is exported only at rest.
    Held { path: String, holders: String },
    /// The file the export would be written to is there already; it is never written over.
    TargetExists { path: String },
    /// The copy the export reads (the source itself is never opened) could not be made.
    Copy { path: String, detail: String },
    /// The copy could not be opened, or migrated to the build's ledger.
    Open(OpenError),
    /// The copy could not be judged (the read-only probes failed).
    Probe(StoreError),
    /// An earlier generation of ctxloom wrote the store, which this build cannot open: it is
    /// exported by the build that wrote it, with `ctxloom store export`, and this one carries it.
    PreviousGeneration { path: String, level: u64 },
    /// The transfer refused the rows, or could not write them.
    Transfer(angzarr_store_transfer::ExportError),
    /// The export could not be written, or put where it is named.
    Write { path: String, detail: String },
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ExportError {}

impl Diagnostic for ExportError {
    fn code(&self) -> &str {
        match self {
            ExportError::NoStore { .. } => code!("export-no-store"),
            ExportError::Held { .. } => code!("export-held"),
            ExportError::TargetExists { .. } => code!("export-target-exists"),
            ExportError::Copy { .. } => code!("export-copy-failed"),
            ExportError::Open(error) => error.code(),
            ExportError::Probe(error) => Diagnostic::code(error),
            ExportError::PreviousGeneration { .. } => code!("export-previous-generation"),
            ExportError::Transfer(error) => error.code(),
            ExportError::Write { .. } => code!("export-write-failed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ExportError::NoStore { path } | ExportError::TargetExists { path } => {
                vec![("path", path.as_str().into())]
            }
            ExportError::Held { path, holders } => vec![
                ("path", path.as_str().into()),
                ("holders", holders.as_str().into()),
            ],
            ExportError::Copy { path, detail } | ExportError::Write { path, detail } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            ExportError::Open(error) => error.args(),
            ExportError::Probe(error) => Diagnostic::args(error),
            ExportError::PreviousGeneration { path, level } => {
                vec![("path", path.as_str().into()), ("level", Arg::Uint(*level))]
            }
            ExportError::Transfer(error) => error.args(),
        }
    }
}

/// Why the previous generation's store could not be carried. The old store is never changed by
/// any of these but a swap's own renames (a refusal before them leaves it byte for byte); what the
/// carry made on the way stays in its scratch directory, `carry-*` beside the store, for a
/// reader of what went wrong.
#[derive(Debug)]
pub enum CarryError {
    /// The previous generation's export is not beside the store: the previous ctxloom build has to
    /// make it first (`ctxloom store export`).
    NoExport { path: String, level: u64 },
    /// Another process has the store open, or another carry is on.
    Held { path: String, holders: String },
    /// The store could not be judged or copied.
    Probe(StoreError),
    /// A file of the carry's could not be made, read, written or renamed.
    Files { path: String, detail: String },
    /// A record of the export is no JSON.
    Unreadable { line: u64, detail: String },
    /// The rewrite refused a record.
    Rewrite {
        line: u64,
        code: String,
        detail: String,
    },
    /// This build's descriptors or import refused the rewritten export.
    Import(angzarr_store_transfer::ImportError),
    /// The fresh store could not be opened.
    Open(OpenError),
    /// The fresh store is not what was meant: it is not current, or holds other pages than the
    /// export's.
    Unverified { detail: String },
    /// A name the swap would write is taken: nothing is written over a file.
    Taken { path: String },
}

impl fmt::Display for CarryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for CarryError {}

impl CarryError {
    /// The code, for a place that holds it as `&'static str`.
    pub(crate) fn static_code(&self) -> &'static str {
        match self {
            CarryError::NoExport { .. } => code!("carry-no-export"),
            CarryError::Held { .. } => code!("carry-held"),
            CarryError::Probe(_) => code!("carry-probe-failed"),
            CarryError::Files { .. } => code!("carry-files-failed"),
            CarryError::Unreadable { .. } => code!("carry-export-unreadable"),
            CarryError::Rewrite { .. } => code!("carry-rewrite-refused"),
            CarryError::Import(_) => code!("carry-import-refused"),
            CarryError::Open(_) => code!("carry-open-failed"),
            CarryError::Unverified { .. } => code!("carry-unverified"),
            CarryError::Taken { .. } => code!("carry-name-taken"),
        }
    }
}

impl Diagnostic for CarryError {
    fn code(&self) -> &str {
        match self {
            CarryError::Probe(error) => Diagnostic::code(error),
            CarryError::Import(error) => error.code(),
            CarryError::Open(error) => error.code(),
            own => own.static_code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CarryError::NoExport { path, level } => {
                vec![("path", path.as_str().into()), ("level", Arg::Uint(*level))]
            }
            CarryError::Held { path, holders } => vec![
                ("path", path.as_str().into()),
                ("holders", holders.as_str().into()),
            ],
            CarryError::Probe(error) => Diagnostic::args(error),
            CarryError::Files { path, detail } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            CarryError::Unreadable { line, detail } => vec![
                ("line", Arg::Uint(*line)),
                ("ext_err_txt", detail.as_str().into()),
            ],
            CarryError::Rewrite { line, code, detail } => vec![
                ("line", Arg::Uint(*line)),
                ("cause", code.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            CarryError::Import(error) => error.args(),
            CarryError::Open(error) => error.args(),
            CarryError::Unverified { detail } => vec![("detail", detail.as_str().into())],
            CarryError::Taken { path } => vec![("path", path.as_str().into())],
        }
    }
}

/// This crate's en-US messages.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

impl fmt::Display for StoreOpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for StoreOpenError {}

impl Diagnostic for StoreOpenError {
    fn code(&self) -> &str {
        match self {
            StoreOpenError::UnsafeProject(unsafe_id) => unsafe_id.static_code(),
            StoreOpenError::Open(error) => error.code(),
            StoreOpenError::ProjectDirUnmade { .. } => code!("project-dir-unmade"),
            StoreOpenError::PreviousGeneration { .. } => code!("previous-generation"),
            StoreOpenError::Carry(error) => error.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StoreOpenError::UnsafeProject(unsafe_id) => unsafe_id.args(),
            StoreOpenError::Open(error) => error.args(),
            StoreOpenError::ProjectDirUnmade { path, detail } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            StoreOpenError::PreviousGeneration { path, level } => {
                vec![("path", path.as_str().into()), ("level", Arg::Uint(*level))]
            }
            StoreOpenError::Carry(error) => error.args(),
        }
    }
}

impl StoreOpenError {
    /// The error as the store's own: how the port carries it in a
    /// `StoreError`.
    pub fn into_store_error(self) -> StoreError {
        match self {
            StoreOpenError::UnsafeProject(unsafe_id) => StoreError::Unavailable(Cause::new(
                unsafe_id.static_code(),
                unsafe_id
                    .id()
                    .map(|id| ("id", PortArg::Str(id.to_string()))),
            )),
            StoreOpenError::Open(error) => error.into_store_error(),
            StoreOpenError::ProjectDirUnmade { path, detail } => {
                StoreError::Unavailable(Cause::new(
                    code!("project-dir-unmade"),
                    [
                        ("path", PortArg::Str(path)),
                        ("ext_err_txt", PortArg::Str(detail)),
                    ],
                ))
            }
            StoreOpenError::PreviousGeneration { path, level } => {
                StoreError::Unavailable(Cause::new(
                    code!("previous-generation"),
                    [
                        ("path", PortArg::Str(path)),
                        ("level", PortArg::Uint(level)),
                    ],
                ))
            }
            StoreOpenError::Carry(error) => StoreError::Unavailable(Cause::new(
                code!("carry-failed"),
                [("detail", PortArg::Str(error.to_string()))],
            )),
        }
    }
}

/// One value of every error here, the opener's included, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut all = sqlite_store_opener::diagnostic_samples();
    all.push(Box::new(StoreOpenError::ProjectDirUnmade {
        path: "/home/u/.ctxloom/projects/p".to_string(),
        detail: "permission denied".to_string(),
    }));
    let path = "/home/u/.ctxloom/ctxloom.db".to_string();
    let detail = "permission denied".to_string();
    all.push(Box::new(ExportError::NoStore { path: path.clone() }));
    all.push(Box::new(ExportError::Held {
        path: path.clone(),
        holders: "pid 7 holds 3".to_string(),
    }));
    all.push(Box::new(ExportError::TargetExists { path: path.clone() }));
    all.push(Box::new(ExportError::Copy {
        path: path.clone(),
        detail: detail.clone(),
    }));
    all.push(Box::new(ExportError::Write {
        path: path.clone(),
        detail,
    }));
    all.push(Box::new(ExportError::PreviousGeneration { path, level: 7 }));
    all.push(Box::new(StoreOpenError::PreviousGeneration {
        path: "/home/u/.ctxloom/ctxloom.db".to_string(),
        level: 7,
    }));
    let path = "/home/u/.ctxloom/ctxloom.db".to_string();
    for error in [
        CarryError::NoExport {
            path: "/home/u/.ctxloom/ctxloom.db.export.jsonl".to_string(),
            level: 7,
        },
        CarryError::Held {
            path: path.clone(),
            holders: "pid 7 holds 3".to_string(),
        },
        CarryError::Files {
            path: path.clone(),
            detail: "permission denied".to_string(),
        },
        CarryError::Unreadable {
            line: 3,
            detail: "expected value".to_string(),
        },
        CarryError::Rewrite {
            line: 3,
            code: "store-carry-unknown-enum".to_string(),
            detail: "an enum no build knew".to_string(),
        },
        CarryError::Unverified {
            detail: "the new store holds 5 pages, the export 6".to_string(),
        },
        CarryError::Taken { path },
    ] {
        all.push(Box::new(error));
    }
    all.extend(angzarr_store_transfer::diagnostic_samples());
    all
}
