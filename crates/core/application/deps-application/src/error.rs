//! Why a remote or dependency command did not complete, and what it noticed
//! on the way. Every message is in `locales/en-US/messages.ftl`; a read-model
//! or adapter error passes through as itself.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};
use exit_code::{Exit, ExitClass};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A command that did not complete.
#[derive(Debug)]
pub enum AppError {
    /// An adapter's error, as itself: something broke.
    Cause(Box<dyn Diagnostic>),
    /// A refusal of the read model (the registry's, the lock's), as itself:
    /// the request or the state forbids it (ruling 152: a decline).
    Declined(Box<dyn Diagnostic>),
    /// A file could not be read or written.
    File { what: String, cause: Report },
    /// A name or an address left out.
    Required { what: String },
    /// A repository no remote is registered for.
    NotRegistered { url: String },
    /// The same item referenced at differing commits: one line each (the
    /// item and its commits, shortened).
    Conflict { items: String },
    /// Dependencies that could not be installed.
    PullFailed { count: u64, refs: String },
    /// A remote that could not be browsed.
    Browse { remote: String, cause: Report },
    /// A remote preview or removal of one that is not there.
    NoRemoteNamed { name: String },
    /// `remote default` without a name or `--unset`.
    DefaultNeedsName,
    /// A name that is neither a local bundle nor a locked dependency.
    NothingToHold { name: String, verb: String },
    /// A bundle of this project that is not there.
    BundleNotFound { name: String },
    /// A move to a place that is neither a remote nor a directory.
    BadDestination { to: String, known: String },
    /// A publish that did not land.
    Publish { remote: String, cause: Report },
    /// A pull request, which needs a forge with an API (GitHub's).
    PullRequestNeedsForge { remote: String, forge: String },
    /// `remote discover` of a source that cannot be searched.
    DiscoverSource { source: String },
    /// `remote discover` whose search failed, and why.
    DiscoverFailed { cause: Report },
    /// A file with nothing in it, which would replace the remote's with
    /// nothing.
    EmptyFile { path: String },
    /// A single-reference check whose repository could not be fetched.
    CloneNotRefreshed { url: String, cause: Report },
    /// A reference that does not name a remote bundle.
    NotRemoteReference { reference: String },
    /// A clone that could not be read for a bundle.
    Unreadable { what: String, cause: Report },
    /// The project refresh a consented pull ran was refused or failed; the
    /// pull itself landed.
    RefreshAborted { cause: Report },
    /// An address that names no repository, so no place to cache one.
    NoRepository { url: String },
    /// A reference that names no bundle path.
    NoBundlePath { identity: String },
    /// A bundle a pin names that the repository has not at its commit.
    BundleNotAtCommit {
        bundle: String,
        url: String,
        sha: String,
        dir: String,
    },
    /// A tree at a commit that holds no `bundle.yaml`.
    NotABundle { identity: String, sha: String },
    /// A bundle the repository lacks at a commit.
    NoSuchBundle { sha: String },
    /// A lock entry that does not parse.
    Unparseable { identity: String },
    /// A build with no forge adapter.
    NoForge,
    /// A search of the remotes with none configured.
    NoRemotesConfigured,
    /// An answer that could not be written out; the writer's own words.
    Output { detail: String },
    /// A bundle moved to a remote whose source could not be removed: it now
    /// exists in both places.
    MoveStranded {
        bundle: String,
        path: String,
        cause: Report,
    },
    /// A repository's installed tree that could not be read for a search of
    /// the remotes.
    RemoteUnreadable { remote: String, cause: Report },
}

impl AppError {
    /// A refusal of the read model, as itself: a decline. An adapter's
    /// error is [`AppError::Cause`].
    pub fn cause(error: impl Diagnostic + 'static) -> AppError {
        AppError::Declined(Box::new(error))
    }
}

impl From<AppError> for Report {
    fn from(error: AppError) -> Report {
        Report::of(&error)
    }
}

impl ExitClass for AppError {
    /// How a command this ends exits (rulings 152, 153): failed (32) when
    /// something broke (an adapter, a file, a clone, a fetch, a publish, a
    /// pull); refused (48) when the request or the state declines it (a name
    /// nobody has, a conflict, a destination taken, a refused refresh).
    fn exit(&self) -> Exit {
        match self {
            AppError::Cause(_)
            | AppError::File { .. }
            | AppError::PullFailed { .. }
            | AppError::Browse { .. }
            | AppError::Publish { .. }
            | AppError::DiscoverFailed { .. }
            | AppError::CloneNotRefreshed { .. }
            | AppError::Unreadable { .. }
            | AppError::BundleNotAtCommit { .. }
            | AppError::NotABundle { .. }
            | AppError::NoSuchBundle { .. }
            | AppError::RemoteUnreadable { .. }
            | AppError::Output { .. }
            | AppError::MoveStranded { .. }
            | AppError::NoForge => Exit::FAILED,
            AppError::NoRemotesConfigured => Exit::REFUSED,
            AppError::Declined(_)
            | AppError::Required { .. }
            | AppError::NotRegistered { .. }
            | AppError::Conflict { .. }
            | AppError::NoRemoteNamed { .. }
            | AppError::DefaultNeedsName
            | AppError::NothingToHold { .. }
            | AppError::BundleNotFound { .. }
            | AppError::BadDestination { .. }
            | AppError::PullRequestNeedsForge { .. }
            | AppError::DiscoverSource { .. }
            | AppError::EmptyFile { .. }
            | AppError::NotRemoteReference { .. }
            | AppError::RefreshAborted { .. }
            | AppError::NoRepository { .. }
            | AppError::NoBundlePath { .. }
            | AppError::Unparseable { .. } => Exit::REFUSED,
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for AppError {}

impl Diagnostic for AppError {
    fn code(&self) -> &str {
        match self {
            AppError::Cause(cause) | AppError::Declined(cause) => cause.code(),
            AppError::File { .. } => code!("file"),
            AppError::Required { .. } => code!("required"),
            AppError::NotRegistered { .. } => code!("not-registered"),
            AppError::Conflict { .. } => code!("conflict"),
            AppError::PullFailed { .. } => code!("pull-failed"),
            AppError::Browse { .. } => code!("browse"),
            AppError::NoRemoteNamed { .. } => code!("no-remote-named"),
            AppError::DefaultNeedsName => code!("default-needs-name"),
            AppError::NothingToHold { .. } => code!("nothing-to-hold"),
            AppError::BundleNotFound { .. } => code!("bundle-not-found"),
            AppError::BadDestination { .. } => code!("bad-destination"),
            AppError::Publish { .. } => code!("publish"),
            AppError::PullRequestNeedsForge { .. } => code!("pull-request-needs-forge"),
            AppError::DiscoverSource { .. } => code!("discover-source"),
            AppError::DiscoverFailed { .. } => code!("discover-failed"),
            AppError::EmptyFile { .. } => code!("empty-file"),
            AppError::CloneNotRefreshed { .. } => code!("clone-not-refreshed"),
            AppError::NotRemoteReference { .. } => code!("not-remote-reference"),
            AppError::Unreadable { .. } => code!("unreadable"),
            AppError::RefreshAborted { .. } => code!("refresh-aborted"),
            AppError::NoRepository { .. } => code!("no-repository"),
            AppError::NoBundlePath { .. } => code!("no-bundle-path"),
            AppError::BundleNotAtCommit { .. } => code!("bundle-not-at-commit"),
            AppError::NotABundle { .. } => code!("not-a-bundle"),
            AppError::NoSuchBundle { .. } => code!("no-such-bundle"),
            AppError::Unparseable { .. } => code!("unparseable"),
            AppError::NoForge => code!("no-forge"),
            AppError::NoRemotesConfigured => code!("no-remotes-configured"),
            AppError::Output { .. } => code!("output"),
            AppError::MoveStranded { .. } => code!("move-stranded"),
            AppError::RemoteUnreadable { .. } => code!("remote-unreadable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            AppError::Cause(cause) | AppError::Declined(cause) => cause.args(),
            AppError::File { what, cause } | AppError::Unreadable { what, cause } => {
                vec![
                    ("what", what.as_str().into()),
                    ("cause", Arg::nested(cause)),
                ]
            }
            AppError::Required { what } => vec![("what", what.as_str().into())],
            AppError::RefreshAborted { cause } | AppError::DiscoverFailed { cause } => {
                vec![("cause", Arg::nested(cause))]
            }
            AppError::NotRegistered { url } | AppError::NoRepository { url } => {
                vec![("url", url.as_str().into())]
            }
            AppError::Conflict { items } => vec![("items", items.as_str().into())],
            AppError::PullFailed { count, refs } => {
                vec![("count", (*count).into()), ("refs", refs.as_str().into())]
            }
            AppError::Browse { remote, cause }
            | AppError::Publish { remote, cause }
            | AppError::RemoteUnreadable { remote, cause } => vec![
                ("remote", remote.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            AppError::NoRemoteNamed { name } | AppError::BundleNotFound { name } => {
                vec![("name", name.as_str().into())]
            }
            AppError::DefaultNeedsName | AppError::NoForge | AppError::NoRemotesConfigured => {
                Vec::new()
            }
            AppError::PullRequestNeedsForge { remote, forge } => vec![
                ("remote", remote.as_str().into()),
                ("forge", forge.as_str().into()),
            ],
            AppError::DiscoverSource { source } => vec![("source", source.as_str().into())],
            AppError::EmptyFile { path } => vec![("path", path.as_str().into())],
            AppError::NothingToHold { name, verb } => vec![
                ("name", name.as_str().into()),
                ("verb", verb.as_str().into()),
            ],
            AppError::BadDestination { to, known } => {
                vec![("to", to.as_str().into()), ("known", known.as_str().into())]
            }
            AppError::CloneNotRefreshed { url, cause } => {
                vec![("url", url.as_str().into()), ("cause", Arg::nested(cause))]
            }
            AppError::NotRemoteReference { reference } => {
                vec![("reference", reference.as_str().into())]
            }
            AppError::NoBundlePath { identity } => vec![("identity", identity.as_str().into())],
            AppError::Output { detail } => vec![("detail", detail.as_str().into())],
            AppError::MoveStranded {
                bundle,
                path,
                cause,
            } => vec![
                ("bundle", bundle.as_str().into()),
                ("path", path.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            AppError::BundleNotAtCommit {
                bundle,
                url,
                sha,
                dir,
            } => vec![
                ("bundle", bundle.as_str().into()),
                ("url", url.as_str().into()),
                ("sha", sha.as_str().into()),
                ("dir", dir.as_str().into()),
            ],
            AppError::NotABundle { identity, sha } => vec![
                ("identity", identity.as_str().into()),
                ("sha", sha.as_str().into()),
            ],
            AppError::NoSuchBundle { sha } => vec![("sha", sha.as_str().into())],
            AppError::Unparseable { identity } => vec![("identity", identity.as_str().into())],
        }
    }
}

/// Something a command noticed and did not stop for: said on the error stream
/// as a warning, with what to do about it. Every one is its code and args;
/// a cause beneath one is the diagnostic of the layer that failed, rendered
/// from its own message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Notice {
    /// A part of the closure that could not be read, and why.
    Unexpanded { what: String, cause: Report },
    /// What a pin brings in, which could not be listed, and why.
    Unlisted {
        identity: String,
        sha: String,
        cause: Report,
    },
    /// A remote that is registered whose repository could not be cloned: its
    /// content was not fetched, and `remote show` tries again.
    RemoteNotFetched { remote: String, cause: Report },
    /// A repository reached by reference that no remote is registered for
    /// (the first is the call's refusal; the others are said here).
    RemoteUnregistered { url: String },
    /// A repository whose clone could not be brought up to date.
    FetchFailed { url: String, cause: Report },
    /// A constraint that could not be resolved: skipped.
    ResolveSkipped {
        identity: String,
        constraint: String,
        cause: Report,
    },
    /// A remote parent profile that is not a bundle-profile reference.
    ParentNotBundleProfile { parent: String },
    /// A remote parent profile its bundle lacks.
    ParentProfileMissing { identity: String, name: String },
    /// A remote parent profile whose bundle is not at the pinned commit.
    ParentBundleMissing { identity: String, sha: String },
    /// A remote parent profile whose bundle could not be read.
    ParentUnreadable { identity: String, cause: Report },
    /// A closure that is incomplete, and the lockfile entries kept.
    ClosureIncomplete { unreachable: u64, kept: u64 },
    /// A closure that is incomplete in an upgrade, which keeps the entries
    /// it owns.
    ClosureIncompleteUpgrade { unreachable: u64 },
    /// A pin moved whose cached tree could not be moved with it.
    TreeNotMoved {
        identity: String,
        commit: String,
        cause: Report,
    },
    /// A refresh preview that could not be made.
    RefreshPreviewFailed { cause: Report },
    /// A hold or release of a local bundle, which the lock does not track.
    LocalNotTracked { name: String, verb: String },
    /// A check entry that could not be parsed: skipped.
    CheckUnparseable { reference: String, cause: Report },
    /// A check entry whose constraint could not be resolved: skipped.
    CheckUnresolvable {
        reference: String,
        constraint: String,
        cause: Report,
    },
}

impl Notice {
    /// What a pin brings in, which could not be listed.
    pub fn unlisted(identity: &str, sha: &str, cause: &dyn Diagnostic) -> Notice {
        Notice::Unlisted {
            identity: identity.to_string(),
            sha: sha.get(..7).unwrap_or(sha).to_string(),
            cause: Report::of(cause),
        }
    }

    /// A registered remote whose repository could not be cloned.
    pub fn remote_not_fetched(remote: &str, cause: &Report) -> Notice {
        Notice::RemoteNotFetched {
            remote: remote.to_string(),
            cause: cause.clone(),
        }
    }

    /// A part of the closure that could not be read.
    pub fn unexpanded(what: impl Into<String>, cause: &dyn Diagnostic) -> Notice {
        Notice::Unexpanded {
            what: what.into(),
            cause: Report::of(cause),
        }
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Notice {
    fn code(&self) -> &str {
        match self {
            Notice::Unexpanded { .. } => code!("notice-unexpanded"),
            Notice::Unlisted { .. } => code!("notice-unlisted"),
            Notice::RemoteNotFetched { .. } => code!("notice-remote-not-fetched"),
            Notice::RemoteUnregistered { .. } => code!("notice-remote-unregistered"),
            Notice::FetchFailed { .. } => code!("notice-fetch-failed"),
            Notice::ResolveSkipped { .. } => code!("notice-resolve-skipped"),
            Notice::ParentNotBundleProfile { .. } => code!("notice-parent-not-bundle-profile"),
            Notice::ParentProfileMissing { .. } => code!("notice-parent-profile-missing"),
            Notice::ParentBundleMissing { .. } => code!("notice-parent-bundle-missing"),
            Notice::ParentUnreadable { .. } => code!("notice-parent-unreadable"),
            Notice::ClosureIncomplete { .. } => code!("notice-closure-incomplete"),
            Notice::ClosureIncompleteUpgrade { .. } => code!("notice-closure-incomplete-upgrade"),
            Notice::TreeNotMoved { .. } => code!("notice-tree-not-moved"),
            Notice::RefreshPreviewFailed { .. } => code!("notice-refresh-preview-failed"),
            Notice::LocalNotTracked { .. } => code!("notice-local-not-tracked"),
            Notice::CheckUnparseable { .. } => code!("notice-check-unparseable"),
            Notice::CheckUnresolvable { .. } => code!("notice-check-unresolvable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Notice::Unexpanded { what, cause } => vec![
                ("what", what.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::Unlisted {
                identity,
                sha,
                cause,
            } => vec![
                ("identity", identity.as_str().into()),
                ("sha", sha.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::RemoteNotFetched { remote, cause } => vec![
                ("remote", remote.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::RemoteUnregistered { url } => vec![("url", url.as_str().into())],
            Notice::FetchFailed { url, cause } => {
                vec![("url", url.as_str().into()), ("cause", Arg::nested(cause))]
            }
            Notice::ResolveSkipped {
                identity,
                constraint,
                cause,
            } => vec![
                ("identity", identity.as_str().into()),
                ("constraint", constraint.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::ParentNotBundleProfile { parent } => vec![("parent", parent.as_str().into())],
            Notice::ParentProfileMissing { identity, name } => vec![
                ("identity", identity.as_str().into()),
                ("name", name.as_str().into()),
            ],
            Notice::ParentBundleMissing { identity, sha } => vec![
                ("identity", identity.as_str().into()),
                ("sha", sha.as_str().into()),
            ],
            Notice::ParentUnreadable { identity, cause } => vec![
                ("identity", identity.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::ClosureIncomplete { unreachable, kept } => {
                vec![
                    ("unreachable", (*unreachable).into()),
                    ("kept", (*kept).into()),
                ]
            }
            Notice::ClosureIncompleteUpgrade { unreachable } => {
                vec![("unreachable", (*unreachable).into())]
            }
            Notice::TreeNotMoved {
                identity,
                commit,
                cause,
            } => vec![
                ("identity", identity.as_str().into()),
                ("commit", commit.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::RefreshPreviewFailed { cause } => vec![("cause", Arg::nested(cause))],
            Notice::LocalNotTracked { name, verb } => vec![
                ("name", name.as_str().into()),
                ("verb", verb.as_str().into()),
            ],
            Notice::CheckUnparseable { reference, cause } => vec![
                ("reference", reference.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            Notice::CheckUnresolvable {
                reference,
                constraint,
                cause,
            } => vec![
                ("reference", reference.as_str().into()),
                ("constraint", constraint.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
// A table of one value per variant: its length is the variant count.
#[allow(clippy::too_many_lines)]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    let cause = || Report::of(&AppError::NoRemoteNamed { name: s("origin") });
    vec![
        Box::new(AppError::File {
            what: s("lock.yaml"),
            cause: cause(),
        }),
        Box::new(AppError::Required { what: s("name") }),
        Box::new(AppError::NotRegistered {
            url: s("file:///srv/r.git"),
        }),
        Box::new(AppError::Conflict {
            items: s("\n  a @ 1111111, 2222222"),
        }),
        Box::new(AppError::PullFailed {
            count: 1,
            refs: s("ctxloom+git://h/r//bundles/a"),
        }),
        Box::new(AppError::Browse {
            remote: s("origin"),
            cause: cause(),
        }),
        Box::new(AppError::NoRemoteNamed { name: s("origin") }),
        Box::new(AppError::DefaultNeedsName),
        Box::new(AppError::NothingToHold {
            name: s("typo"),
            verb: s("hold"),
        }),
        Box::new(AppError::BundleNotFound { name: s("demo") }),
        Box::new(AppError::BadDestination {
            to: s("nowhere"),
            known: s(" (configured remotes: origin)"),
        }),
        Box::new(AppError::Publish {
            remote: s("origin"),
            cause: cause(),
        }),
        Box::new(AppError::PullRequestNeedsForge {
            remote: s("team"),
            forge: s("git"),
        }),
        Box::new(AppError::DiscoverSource {
            source: s("gitlab"),
        }),
        Box::new(AppError::DiscoverFailed { cause: cause() }),
        Box::new(AppError::EmptyFile {
            path: s("fragments/empty.md"),
        }),
        Box::new(AppError::CloneNotRefreshed {
            url: s("file:///srv/r.git"),
            cause: cause(),
        }),
        Box::new(AppError::NotRemoteReference {
            reference: s("demo"),
        }),
        Box::new(AppError::Unreadable {
            what: s("demo"),
            cause: cause(),
        }),
        Box::new(AppError::RefreshAborted { cause: cause() }),
        Box::new(AppError::NoRepository { url: s("bundles") }),
        Box::new(AppError::NoBundlePath {
            identity: s("ctxloom+git://h/r//bundles/a"),
        }),
        Box::new(AppError::BundleNotAtCommit {
            bundle: s("a"),
            url: s("file:///srv/r.git"),
            sha: s("abc1234"),
            dir: s(".ctxloom/content/bundles/v2"),
        }),
        Box::new(AppError::NotABundle {
            identity: s("ctxloom+git://h/r//bundles/a"),
            sha: s("abc1234"),
        }),
        Box::new(AppError::NoSuchBundle { sha: s("abc1234") }),
        Box::new(AppError::Unparseable {
            identity: s("garbage"),
        }),
        Box::new(AppError::NoForge),
        Box::new(AppError::NoRemotesConfigured),
        Box::new(AppError::Output {
            detail: s("broken pipe"),
        }),
        Box::new(AppError::MoveStranded {
            bundle: s("demo"),
            path: s("/p/.ctxloom/content/bundles/v2/demo"),
            cause: cause(),
        }),
        Box::new(AppError::RemoteUnreadable {
            remote: s("origin"),
            cause: cause(),
        }),
        Box::new(Notice::unlisted(
            "ctxloom+git://h/r//bundles/a",
            "0123456789",
            &AppError::NoRemoteNamed { name: s("origin") },
        )),
        Box::new(Notice::unexpanded(
            "ctxloom+git://h/r//bundles/a",
            &AppError::NoRemoteNamed { name: s("origin") },
        )),
        Box::new(Notice::remote_not_fetched("origin", &cause())),
        Box::new(Notice::RemoteUnregistered {
            url: s("file:///srv/r.git"),
        }),
        Box::new(Notice::FetchFailed {
            url: s("file:///srv/r.git"),
            cause: cause(),
        }),
        Box::new(Notice::ResolveSkipped {
            identity: s("ctxloom+git://h/r//bundles/a"),
            constraint: s("^1"),
            cause: cause(),
        }),
        Box::new(Notice::ParentNotBundleProfile { parent: s("x") }),
        Box::new(Notice::ParentProfileMissing {
            identity: s("ctxloom+git://h/r//bundles/a"),
            name: s("dev"),
        }),
        Box::new(Notice::ParentBundleMissing {
            identity: s("ctxloom+git://h/r//bundles/a"),
            sha: s("abc1234"),
        }),
        Box::new(Notice::ParentUnreadable {
            identity: s("ctxloom+git://h/r//bundles/a"),
            cause: cause(),
        }),
        Box::new(Notice::ClosureIncomplete {
            unreachable: 2,
            kept: 1,
        }),
        Box::new(Notice::ClosureIncompleteUpgrade { unreachable: 2 }),
        Box::new(Notice::TreeNotMoved {
            identity: s("ctxloom+git://h/r//bundles/a"),
            commit: s("0123456789abcdef"),
            cause: cause(),
        }),
        Box::new(Notice::RefreshPreviewFailed { cause: cause() }),
        Box::new(Notice::LocalNotTracked {
            name: s("demo"),
            verb: s("hold"),
        }),
        Box::new(Notice::CheckUnparseable {
            reference: s("garbage"),
            cause: cause(),
        }),
        Box::new(Notice::CheckUnresolvable {
            reference: s("ctxloom+git://h/r//bundles/a"),
            constraint: s("^9"),
            cause: cause(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
