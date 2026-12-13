//! Why a bundle's files could not be read. A third party's text (the OS's)
//! is the arg `ext_err_txt`, verbatim.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ContentError {
    /// The bundles directory could not be listed.
    ListRoot { path: String, detail: String },
    /// A directory inside a bundle could not be listed.
    ListDir { path: String, detail: String },
    /// A file could not be read.
    ReadFile { path: String, detail: String },
    /// A secrets overlay that others can read: its secrets are not read from it.
    OverlayNotPrivate { path: String, mode: String },
    /// A name that is no bundle's path (it climbs, or is absolute).
    BadName { name: String },
    /// A path inside a bundle that is absolute, climbs out, or goes through a link.
    BadPath { path: String },
    /// A file could not be written.
    WriteFile { path: String, detail: String },
    /// A file or a directory could not be taken away.
    RemovePath { path: String, detail: String },
    /// A directory could not be made.
    MakeDir { path: String, detail: String },
    /// A path could not be renamed (an atomic operation's one step).
    Rename {
        from: String,
        to: String,
        detail: String,
    },
    /// A directory a rename changed could not be made durable.
    SyncDir { path: String, detail: String },
    /// A request id that is not one plain name (its staging and its trash
    /// slot are named by it).
    BadRequest { request_id: String },
    /// A link where the tree's private working state lives (`state/`,
    /// `state/staging`, `state/trash`, or the `<tree>.staging` beside it):
    /// a write would create and remove files wherever it points.
    StateLink { path: String },
    /// The lock a write takes on its target could not be taken.
    Lock { path: String, detail: String },
    /// The bytes handed to a replace are not the ones its intent names.
    NotPlanned {
        path: String,
        expected: String,
        found: String,
    },
}

impl ContentError {
    pub(crate) fn list_dir(path: String, detail: String) -> ContentError {
        ContentError::ListDir { path, detail }
    }

    pub(crate) fn make_dir(path: String, detail: String) -> ContentError {
        ContentError::MakeDir { path, detail }
    }

    pub(crate) fn remove_path(path: String, detail: String) -> ContentError {
        ContentError::RemovePath { path, detail }
    }

    pub(crate) fn sync_dir(path: String, detail: String) -> ContentError {
        ContentError::SyncDir { path, detail }
    }

    pub(crate) fn write_file(path: String, detail: String) -> ContentError {
        ContentError::WriteFile { path, detail }
    }
}

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ContentError {}

impl Diagnostic for ContentError {
    fn code(&self) -> &str {
        match self {
            ContentError::ListRoot { .. } => code!("list-root"),
            ContentError::ListDir { .. } => code!("list-dir"),
            ContentError::ReadFile { .. } => code!("read-file"),
            ContentError::BadName { .. } => code!("bad-name"),
            ContentError::BadPath { .. } => code!("bad-path"),
            ContentError::OverlayNotPrivate { .. } => code!("overlay-not-private"),
            ContentError::WriteFile { .. } => code!("write-file"),
            ContentError::RemovePath { .. } => code!("remove-path"),
            ContentError::MakeDir { .. } => code!("make-dir"),
            ContentError::Rename { .. } => code!("rename"),
            ContentError::SyncDir { .. } => code!("sync-dir"),
            ContentError::BadRequest { .. } => code!("bad-request"),
            ContentError::StateLink { .. } => code!("state-link"),
            ContentError::Lock { .. } => code!("lock"),
            ContentError::NotPlanned { .. } => code!("not-planned"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ContentError::ListRoot { path, detail }
            | ContentError::ListDir { path, detail }
            | ContentError::ReadFile { path, detail }
            | ContentError::WriteFile { path, detail }
            | ContentError::RemovePath { path, detail }
            | ContentError::MakeDir { path, detail }
            | ContentError::SyncDir { path, detail }
            | ContentError::Lock { path, detail } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            ContentError::BadName { name } => vec![("name", name.as_str().into())],
            ContentError::OverlayNotPrivate { path, mode } => vec![
                ("path", path.as_str().into()),
                ("mode", mode.as_str().into()),
            ],
            ContentError::BadPath { path } | ContentError::StateLink { path } => {
                vec![("path", path.as_str().into())]
            }
            ContentError::Rename { from, to, detail } => vec![
                ("from", from.as_str().into()),
                ("to", to.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            ContentError::NotPlanned {
                path,
                expected,
                found,
            } => vec![
                ("path", path.as_str().into()),
                ("expected", expected.as_str().into()),
                ("found", found.as_str().into()),
            ],
            ContentError::BadRequest { request_id } => {
                vec![("request_id", request_id.as_str().into())]
            }
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let (path, detail) = (
        "/p/.ctxloom/content/bundles/v2".to_string(),
        "permission denied".to_string(),
    );
    vec![
        Box::new(ContentError::ListRoot {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::ListDir {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::ReadFile {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::BadName {
            name: "../x".to_string(),
        }),
        Box::new(ContentError::BadPath {
            path: "../x".to_string(),
        }),
        Box::new(ContentError::OverlayNotPrivate {
            path: "/p/.ctxloom/secrets/demo/docs.yaml".to_string(),
            mode: "644".to_string(),
        }),
        Box::new(ContentError::WriteFile {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::RemovePath {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::MakeDir {
            path: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::Rename {
            from: format!("{path}/.ctxloom/state/staging/r/notes"),
            to: path.clone(),
            detail: detail.clone(),
        }),
        Box::new(ContentError::SyncDir { path, detail }),
        Box::new(ContentError::BadRequest {
            request_id: "../x".to_string(),
        }),
        Box::new(ContentError::StateLink {
            path: "/p/.ctxloom/state".to_string(),
        }),
        Box::new(ContentError::Lock {
            path: "config.yaml".to_string(),
            detail: "timed out".to_string(),
        }),
        Box::new(ContentError::NotPlanned {
            path: "config.yaml".to_string(),
            expected: "a1".to_string(),
            found: "b2".to_string(),
        }),
    ]
}
