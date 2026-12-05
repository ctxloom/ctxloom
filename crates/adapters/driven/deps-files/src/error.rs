//! Why the project's dependency files could not be read or written. Every
//! message is in `locales/en-US/messages.ftl`; the file system's own words
//! (third-party text) ride as the `detail` arg.

use std::fmt::{self, Display};
use std::path::Path;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A dependency file that could not be read or written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FilesError {
    /// A file that could not be read.
    Read { path: String, detail: String },
    /// A directory that could not be listed.
    ReadDir { path: String, detail: String },
    /// A file that could not be written.
    Write { path: String, detail: String },
    /// A directory that could not be made.
    Make { path: String, detail: String },
    /// A directory that could not be removed.
    Remove { path: String, detail: String },
    /// A tree that could not be moved into place.
    Rename {
        from: String,
        to: String,
        detail: String,
    },
    /// A bundle name that climbs out of the bundles directory.
    NotBundleName { name: String },
}

impl FilesError {
    /// `path` could not be read.
    pub fn read(path: &Path, detail: impl Display) -> FilesError {
        FilesError::Read {
            path: path.display().to_string(),
            detail: detail.to_string(),
        }
    }

    /// `path` could not be listed.
    pub fn read_dir(path: &Path, detail: impl Display) -> FilesError {
        FilesError::ReadDir {
            path: path.display().to_string(),
            detail: detail.to_string(),
        }
    }

    /// `path` could not be written.
    pub fn write(path: &Path, detail: impl Display) -> FilesError {
        FilesError::Write {
            path: path.display().to_string(),
            detail: detail.to_string(),
        }
    }

    /// `path` could not be made.
    pub fn make(path: &Path, detail: impl Display) -> FilesError {
        FilesError::Make {
            path: path.display().to_string(),
            detail: detail.to_string(),
        }
    }

    /// `path` could not be removed.
    pub fn remove(path: &Path, detail: impl Display) -> FilesError {
        FilesError::Remove {
            path: path.display().to_string(),
            detail: detail.to_string(),
        }
    }

    /// `from` could not be moved to `to`.
    pub fn rename(from: &Path, to: &Path, detail: impl Display) -> FilesError {
        FilesError::Rename {
            from: from.display().to_string(),
            to: to.display().to_string(),
            detail: detail.to_string(),
        }
    }
}

impl From<FilesError> for Report {
    fn from(error: FilesError) -> Report {
        Report::of(&error)
    }
}

impl fmt::Display for FilesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for FilesError {}

impl Diagnostic for FilesError {
    fn code(&self) -> &str {
        match self {
            FilesError::Read { .. } => code!("read"),
            FilesError::ReadDir { .. } => code!("read-dir"),
            FilesError::Write { .. } => code!("write"),
            FilesError::Make { .. } => code!("make"),
            FilesError::Remove { .. } => code!("remove"),
            FilesError::Rename { .. } => code!("rename"),
            FilesError::NotBundleName { .. } => code!("not-bundle-name"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            FilesError::Read { path, detail }
            | FilesError::ReadDir { path, detail }
            | FilesError::Write { path, detail }
            | FilesError::Make { path, detail }
            | FilesError::Remove { path, detail } => vec![
                ("path", path.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            FilesError::Rename { from, to, detail } => vec![
                ("from", from.as_str().into()),
                ("to", to.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            FilesError::NotBundleName { name } => vec![("name", name.as_str().into())],
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let p = Path::new("/p/.ctxloom/lock.yaml");
    vec![
        Box::new(FilesError::read(p, "permission denied")),
        Box::new(FilesError::read_dir(p, "permission denied")),
        Box::new(FilesError::write(p, "disk full")),
        Box::new(FilesError::make(p, "permission denied")),
        Box::new(FilesError::remove(p, "busy")),
        Box::new(FilesError::rename(p, Path::new("/p/new"), "cross-device")),
        Box::new(FilesError::NotBundleName {
            name: "../x".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
