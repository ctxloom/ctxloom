use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// What went wrong on this machine, in the words of the part that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// No setting, no `CTXLOOM_NEXT_DATA_DIR` and no `HOME`.
    NoDataDir,
    /// The data directory was named by a relative path.
    RelativeDataDir {
        path: String,
    },
    /// A worker, role or run name that cannot name a folder.
    BadName {
        name: String,
    },
    /// A path that is not inside the folder it was to be made in.
    Outside {
        path: String,
    },
    Files {
        path: String,
        ext_err_txt: String,
    },
    /// The program's adapter refused to prepare the home.
    Prepare {
        why: String,
    },
    Spawn {
        program: String,
        ext_err_txt: String,
    },
}

impl HostError {
    pub(crate) fn files(path: &std::path::Path, e: &std::io::Error) -> HostError {
        HostError::Files {
            path: path.display().to_string(),
            ext_err_txt: e.to_string(),
        }
    }
}

impl Diagnostic for HostError {
    fn code(&self) -> &str {
        match self {
            HostError::NoDataDir => coded_diagnostic::code!("no-data-dir"),
            HostError::RelativeDataDir { .. } => coded_diagnostic::code!("relative-data-dir"),
            HostError::BadName { .. } => coded_diagnostic::code!("bad-name"),
            HostError::Outside { .. } => coded_diagnostic::code!("outside"),
            HostError::Files { .. } => coded_diagnostic::code!("files"),
            HostError::Prepare { .. } => coded_diagnostic::code!("prepare"),
            HostError::Spawn { .. } => coded_diagnostic::code!("spawn"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            HostError::NoDataDir => vec![],
            HostError::RelativeDataDir { path } | HostError::Outside { path } => {
                vec![("path", path.as_str().into())]
            }
            HostError::BadName { name } => vec![("name", name.as_str().into())],
            HostError::Files { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            HostError::Prepare { why } => vec![("why", why.as_str().into())],
            HostError::Spawn {
                program,
                ext_err_txt,
            } => vec![
                ("program", program.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for HostError {}
