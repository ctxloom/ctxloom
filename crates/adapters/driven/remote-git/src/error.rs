//! Why a git remote could not be read or written. Every message is in
//! `locales/en-US/messages.ftl`; git's own words (third-party text) ride as
//! an arg, never as the message.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A remote that could not be read or written, over git.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GitError {
    /// A read of a repository that was never cloned.
    NotCloned { url: String },
    /// A clone asked into a place that is not of the cache.
    OutsideCache { dir: String },
    /// A directory that could not be cleared.
    Clear { path: String, detail: String },
    /// A directory that could not be made.
    Make { path: String, detail: String },
    /// A file that could not be written.
    Write { path: String, detail: String },
    /// A path that could not be resolved.
    Resolve { path: String, detail: String },
    /// A temporary working clone that could not be made.
    WorkingClone { detail: String },
    /// A directory that holds no git repository.
    NoRepository { path: String },
    /// No git program to run.
    GitMissing,
    /// A git that could not be started.
    Spawn { label: String, detail: String },
    /// A git that did not finish within its limit and was killed.
    TimedOut { label: String, limit: String },
    /// A git that failed, in its own words.
    Said { label: String, said: String },
    /// A git that failed saying nothing: its exit status.
    Exited { label: String, status: String },
    /// A name that is no revision of the clone.
    UnknownRevision { name: String },
    /// A name that is no tag of the clone.
    UnknownTag { name: String },
    /// A clone whose default branch cannot be told.
    NoDefaultBranch,
    /// A commit with no tree at the bundle's place.
    NoTree { path: String, sha: String },
    /// `git cat-file` that gave no answer for an object.
    CatNoAnswer { object: String },
    /// `git cat-file` whose header is not a blob's.
    CatHeader { header: String },
    /// `git cat-file` whose content ends early.
    CatCutShort { object: String },
}

impl GitError {
    /// This error as the port's reason.
    pub fn why(&self) -> Report {
        Report::of(self)
    }
}

impl From<GitError> for Report {
    fn from(error: GitError) -> Report {
        Report::of(&error)
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for GitError {}

impl Diagnostic for GitError {
    fn code(&self) -> &str {
        match self {
            GitError::NotCloned { .. } => code!("not-cloned"),
            GitError::OutsideCache { .. } => code!("outside-cache"),
            GitError::Clear { .. } => code!("clear"),
            GitError::Make { .. } => code!("make"),
            GitError::Write { .. } => code!("write"),
            GitError::Resolve { .. } => code!("resolve"),
            GitError::WorkingClone { .. } => code!("working-clone"),
            GitError::NoRepository { .. } => code!("no-repository"),
            GitError::GitMissing => code!("git-missing"),
            GitError::Spawn { .. } => code!("spawn"),
            GitError::TimedOut { .. } => code!("timed-out"),
            GitError::Said { .. } => code!("said"),
            GitError::Exited { .. } => code!("exited"),
            GitError::UnknownRevision { .. } => code!("unknown-revision"),
            GitError::UnknownTag { .. } => code!("unknown-tag"),
            GitError::NoDefaultBranch => code!("no-default-branch"),
            GitError::NoTree { .. } => code!("no-tree"),
            GitError::CatNoAnswer { .. } => code!("cat-no-answer"),
            GitError::CatHeader { .. } => code!("cat-header"),
            GitError::CatCutShort { .. } => code!("cat-cut-short"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            GitError::NotCloned { url } => vec![("url", url.as_str().into())],
            GitError::OutsideCache { dir } => vec![("dir", dir.as_str().into())],
            GitError::Clear { path, detail }
            | GitError::Make { path, detail }
            | GitError::Write { path, detail }
            | GitError::Resolve { path, detail } => vec![
                ("path", path.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            GitError::WorkingClone { detail } => vec![("detail", detail.as_str().into())],
            GitError::NoRepository { path } => vec![("path", path.as_str().into())],
            GitError::GitMissing | GitError::NoDefaultBranch => Vec::new(),
            GitError::Spawn { label, detail } => vec![
                ("label", label.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            GitError::TimedOut { label, limit } => vec![
                ("label", label.as_str().into()),
                ("limit", limit.as_str().into()),
            ],
            GitError::Said { label, said } => vec![
                ("label", label.as_str().into()),
                ("said", said.as_str().into()),
            ],
            GitError::Exited { label, status } => vec![
                ("label", label.as_str().into()),
                ("status", status.as_str().into()),
            ],
            GitError::UnknownRevision { name } | GitError::UnknownTag { name } => {
                vec![("name", name.as_str().into())]
            }
            GitError::NoTree { path, sha } => {
                vec![("path", path.as_str().into()), ("sha", sha.as_str().into())]
            }
            GitError::CatNoAnswer { object } | GitError::CatCutShort { object } => {
                vec![("object", object.as_str().into())]
            }
            GitError::CatHeader { header } => vec![("header", header.as_str().into())],
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    vec![
        Box::new(GitError::NotCloned {
            url: s("https://example.com/r.git"),
        }),
        Box::new(GitError::OutsideCache { dir: s("/etc") }),
        Box::new(GitError::Clear {
            path: s("/cache/r"),
            detail: s("permission denied"),
        }),
        Box::new(GitError::Make {
            path: s("/cache/r"),
            detail: s("permission denied"),
        }),
        Box::new(GitError::Write {
            path: s("/work/a.md"),
            detail: s("disk full"),
        }),
        Box::new(GitError::Resolve {
            path: s("/nowhere"),
            detail: s("no such file"),
        }),
        Box::new(GitError::WorkingClone {
            detail: s("permission denied"),
        }),
        Box::new(GitError::NoRepository { path: s("/tmp/x") }),
        Box::new(GitError::GitMissing),
        Box::new(GitError::Spawn {
            label: s("clone"),
            detail: s("permission denied"),
        }),
        Box::new(GitError::TimedOut {
            label: s("fetch"),
            limit: s("60s"),
        }),
        Box::new(GitError::Said {
            label: s("fetch"),
            said: s("fatal: repository not found"),
        }),
        Box::new(GitError::Exited {
            label: s("status"),
            status: s("exit status: 1"),
        }),
        Box::new(GitError::UnknownRevision { name: s("nope") }),
        Box::new(GitError::UnknownTag { name: s("v9") }),
        Box::new(GitError::NoDefaultBranch),
        Box::new(GitError::NoTree {
            path: s(".ctxloom/content/bundles/v2/a"),
            sha: s("abc1234"),
        }),
        Box::new(GitError::CatNoAnswer { object: s("abc") }),
        Box::new(GitError::CatHeader {
            header: s("abc missing"),
        }),
        Box::new(GitError::CatCutShort { object: s("abc") }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
