//! Why a forge call did not complete. Every message is in
//! `locales/en-US/messages.ftl`; what the forge or the network said
//! (third-party text) rides as an arg, and a step's failure carries the
//! diagnostic beneath it as its cause. No message holds a token.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A forge call that did not complete.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ForgeError {
    /// A token that cannot be an `Authorization` header; by the variable's
    /// name, never its content.
    TokenNotHeader { var: String },
    /// An HTTP client that could not be made.
    HttpClient { detail: String },
    /// An HTTPS client that could not be made.
    HttpsClient { detail: String },
    /// A system certificate store with no trusted root.
    NoTrustedRoot,
    /// A system certificate store with no trusted root, and what it answered.
    NoTrustedRootSaid { detail: String },
    /// A request that did not get an answer.
    Transport { detail: String },
    /// An error answer: its status.
    Http { status: u16 },
    /// An error answer: its status and what the forge said of it.
    HttpSaid { status: u16, message: String },
    /// An answer that is not JSON.
    NotJson,
    /// An answer without a field it must have, by its path.
    NoField { path: String },
    /// An owner or repository GitHub does not name.
    NotAName { owner: String, repo: String },
    /// A pull request of no files.
    EmptyFileSet { owner: String, repo: String },
    /// A pull request holding an empty file.
    EmptyContent { place: String },
    /// No token, and the forge names no variable to read one from.
    NoTokenVar,
    /// No token in any of the forge's variables.
    NoToken { vars: String },
    /// The repository search failed.
    SearchFailed { cause: Report },
    /// A blob that could not be created.
    CreateBlob { path: String, cause: Report },
    /// The tree that could not be created.
    CreateTree { cause: Report },
    /// The commit that could not be created.
    CreateCommit { cause: Report },
    /// The repository that could not be read.
    GetRepository {
        owner: String,
        repo: String,
        cause: Report,
    },
    /// The base branch that could not be resolved.
    ResolveBranch { branch: String, cause: Report },
    /// The base commit that could not be read.
    ReadBaseCommit { sha: String, cause: Report },
    /// The branch that could not be created.
    CreateBranch { cause: Report },
    /// The pull request that could not be created.
    CreatePullRequest { cause: Report },
}

impl From<ForgeError> for Report {
    fn from(error: ForgeError) -> Report {
        Report::of(&error)
    }
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ForgeError {}

impl Diagnostic for ForgeError {
    fn code(&self) -> &str {
        match self {
            ForgeError::TokenNotHeader { .. } => code!("token-not-header"),
            ForgeError::HttpClient { .. } => code!("http-client"),
            ForgeError::HttpsClient { .. } => code!("https-client"),
            ForgeError::NoTrustedRoot => code!("no-trusted-root"),
            ForgeError::NoTrustedRootSaid { .. } => code!("no-trusted-root-said"),
            ForgeError::Transport { .. } => code!("transport"),
            ForgeError::Http { .. } => code!("http"),
            ForgeError::HttpSaid { .. } => code!("http-said"),
            ForgeError::NotJson => code!("not-json"),
            ForgeError::NoField { .. } => code!("no-field"),
            ForgeError::NotAName { .. } => code!("not-a-name"),
            ForgeError::EmptyFileSet { .. } => code!("empty-file-set"),
            ForgeError::EmptyContent { .. } => code!("empty-content"),
            ForgeError::NoTokenVar => code!("no-token-var"),
            ForgeError::NoToken { .. } => code!("no-token"),
            ForgeError::SearchFailed { .. } => code!("search-failed"),
            ForgeError::CreateBlob { .. } => code!("create-blob"),
            ForgeError::CreateTree { .. } => code!("create-tree"),
            ForgeError::CreateCommit { .. } => code!("create-commit"),
            ForgeError::GetRepository { .. } => code!("get-repository"),
            ForgeError::ResolveBranch { .. } => code!("resolve-branch"),
            ForgeError::ReadBaseCommit { .. } => code!("read-base-commit"),
            ForgeError::CreateBranch { .. } => code!("create-branch"),
            ForgeError::CreatePullRequest { .. } => code!("create-pull-request"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ForgeError::TokenNotHeader { var } => vec![("var", var.as_str().into())],
            ForgeError::HttpClient { detail }
            | ForgeError::HttpsClient { detail }
            | ForgeError::NoTrustedRootSaid { detail }
            | ForgeError::Transport { detail } => vec![("detail", detail.as_str().into())],
            ForgeError::Http { status } => vec![("status", u64::from(*status).into())],
            ForgeError::HttpSaid { status, message } => vec![
                ("status", u64::from(*status).into()),
                ("message", message.as_str().into()),
            ],
            ForgeError::NotJson | ForgeError::NoTokenVar | ForgeError::NoTrustedRoot => Vec::new(),
            ForgeError::NoField { path } => vec![("path", path.as_str().into())],
            ForgeError::NotAName { owner, repo } | ForgeError::EmptyFileSet { owner, repo } => {
                vec![
                    ("owner", owner.as_str().into()),
                    ("repo", repo.as_str().into()),
                ]
            }
            ForgeError::EmptyContent { place } => vec![("place", place.as_str().into())],
            ForgeError::NoToken { vars } => vec![("vars", vars.as_str().into())],
            ForgeError::SearchFailed { cause }
            | ForgeError::CreateTree { cause }
            | ForgeError::CreateCommit { cause }
            | ForgeError::CreateBranch { cause }
            | ForgeError::CreatePullRequest { cause } => vec![("cause", Arg::nested(cause))],
            ForgeError::CreateBlob { path, cause } => {
                vec![
                    ("path", path.as_str().into()),
                    ("cause", Arg::nested(cause)),
                ]
            }
            ForgeError::GetRepository { owner, repo, cause } => vec![
                ("owner", owner.as_str().into()),
                ("repo", repo.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            ForgeError::ResolveBranch { branch, cause } => vec![
                ("branch", branch.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            ForgeError::ReadBaseCommit { sha, cause } => {
                vec![("sha", sha.as_str().into()), ("cause", Arg::nested(cause))]
            }
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    let cause = || ForgeError::Http { status: 404 }.into();
    vec![
        Box::new(ForgeError::TokenNotHeader { var: s("GH_TOKEN") }),
        Box::new(ForgeError::HttpClient { detail: s("tls") }),
        Box::new(ForgeError::HttpsClient { detail: s("tls") }),
        Box::new(ForgeError::NoTrustedRoot),
        Box::new(ForgeError::NoTrustedRootSaid {
            detail: s("no such file"),
        }),
        Box::new(ForgeError::Transport {
            detail: s("connection refused"),
        }),
        Box::new(ForgeError::Http { status: 502 }),
        Box::new(ForgeError::HttpSaid {
            status: 403,
            message: s("API rate limit exceeded"),
        }),
        Box::new(ForgeError::NotJson),
        Box::new(ForgeError::NoField {
            path: s("object.sha"),
        }),
        Box::new(ForgeError::NotAName {
            owner: s("a b"),
            repo: s("r"),
        }),
        Box::new(ForgeError::EmptyFileSet {
            owner: s("o"),
            repo: s("r"),
        }),
        Box::new(ForgeError::EmptyContent {
            place: s("o/r/a.md"),
        }),
        Box::new(ForgeError::NoTokenVar),
        Box::new(ForgeError::NoToken {
            vars: s("GH_TOKEN or GITHUB_TOKEN"),
        }),
        Box::new(ForgeError::SearchFailed { cause: cause() }),
        Box::new(ForgeError::CreateBlob {
            path: s("a.md"),
            cause: cause(),
        }),
        Box::new(ForgeError::CreateTree { cause: cause() }),
        Box::new(ForgeError::CreateCommit { cause: cause() }),
        Box::new(ForgeError::GetRepository {
            owner: s("o"),
            repo: s("r"),
            cause: cause(),
        }),
        Box::new(ForgeError::ResolveBranch {
            branch: s("main"),
            cause: cause(),
        }),
        Box::new(ForgeError::ReadBaseCommit {
            sha: s("abc1234"),
            cause: cause(),
        }),
        Box::new(ForgeError::CreateBranch { cause: cause() }),
        Box::new(ForgeError::CreatePullRequest { cause: cause() }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
