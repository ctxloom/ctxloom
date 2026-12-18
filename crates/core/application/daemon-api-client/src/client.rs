//! What a client does with a serving daemon of another build.
//!
//! Admission is by API compatibility, not by build (the Captain, 2026-12-15;
//! it supersedes OD-61/OD-62, "one version runs at a time", for admission).
//! The daemon judges each call's package offer (`daemon_api_contract::negotiate`,
//! the `ctxloom-api` header against `Daemon.accepts`); these functions make the
//! same judgement once, before the client commits to a daemon, from the
//! `accepts` that `GetDaemon` answers.
//!
//! [`reconcile`] is a command's. A client whose full versionator stamp is not
//! the serving daemon's asks it (`GetDaemon`) what it hosts and accepts. Hosting
//! nothing: the daemon is stopped (`StopDaemon`) and the client starts its own,
//! so the installed build takes over a daemon nothing depends on, whether or
//! not it would have accepted the offer. Hosting live runs: it is used as it is
//! when it accepts the client's offer, whatever either stamp
//! ([`Reconciled::Permitted`]), and is never stopped; one that does not accept
//! it refuses the client ([`SkewError::Unaccepted`], exit 48, naming the
//! package and what the daemon accepts).
//!
//! [`reconcile_session`] is a session's (its MCP server's, or any client run as
//! a child of one): it never stops or replaces a daemon, idle or busy, and goes
//! by `Daemon.accepts` alone.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_ports::{Called, DaemonApi};
use exit_code::{Exit, ExitClass};

/// What the client does with the daemon it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciled {
    /// The same stamp: it uses the daemon without asking it anything.
    Same,
    /// Another stamp than the daemon's, where the daemon cannot be replaced
    /// (it hosts live runs, or the call is a session's): it uses the daemon as
    /// it is, which agrees to its offer (it is asked once, by `GetDaemon`, and
    /// never stopped).
    Permitted,
    /// Another stamp, hosting nothing: it was asked to stop, and the client
    /// starts its own.
    Stopped,
}

/// Why the client cannot use the daemon it found.
#[derive(Clone, Debug, PartialEq)]
pub enum SkewError {
    /// The daemon could not be asked.
    Call(Called),
    /// A daemon of another build that the client may not stop (it hosts live
    /// runs, or the caller never stops a daemon) and that does not accept what
    /// the client offers: `why` is the daemon's own judgement of the offer
    /// (`ClientRevisionNewer`, `ClientRevisionUnliftable` or
    /// `ClientRevisionUnoffered`), naming the package and what it accepts.
    Unaccepted {
        own: String,
        daemon: String,
        why: daemon_api_contract::ApiRejection,
    },
}

/// A command's reconcile of its stamp `own`, and the packages it `offer`s,
/// with the serving daemon's (`daemon`, through `api`): another stamp stops a
/// daemon that hosts nothing ([`Reconciled::Stopped`]) and uses one that hosts
/// runs when it accepts the offer ([`Reconciled::Permitted`]), else refuses
/// ([`SkewError::Unaccepted`]).
pub async fn reconcile<A: DaemonApi>(
    api: &A,
    own: &str,
    daemon: &str,
    offer: &daemon_proto::Packages,
) -> Result<Reconciled, SkewError> {
    if own == daemon {
        return Ok(Reconciled::Same);
    }
    let request = daemon_proto::v1::GetDaemonRequest {
        name: "daemon".to_string(),
    };
    let found = api.get_daemon(request).await.map_err(SkewError::Call)?;
    if !found.runs.is_empty() {
        return accepted(own, daemon, &found.accepts, offer);
    }
    let stop = daemon_proto::v1::StopDaemonRequest {
        name: found.name,
        ..daemon_proto::v1::StopDaemonRequest::default()
    };
    match api.stop_daemon(stop).await {
        Ok(_) => Ok(Reconciled::Stopped),
        // A run started between the two calls: the daemon is busy now.
        Err(called)
            if called
                .refusal::<daemon_proto::v1::DaemonHosting>()
                .is_some() =>
        {
            accepted(own, daemon, &found.accepts, offer)
        }
        Err(called) => Err(SkewError::Call(called)),
    }
}

/// A daemon that cannot be replaced, of the stamp `daemon` and accepting
/// `accepts`: used when it agrees to `offer`, otherwise the client is refused.
fn accepted(
    own: &str,
    daemon: &str,
    accepts: &[daemon_proto::v1::PackageRange],
    offer: &daemon_proto::Packages,
) -> Result<Reconciled, SkewError> {
    daemon_api_contract::negotiate(accepts, Some(&offer.text()))
        .map(|_| Reconciled::Permitted)
        .map_err(|refusal| SkewError::Unaccepted {
            own: own.to_string(),
            daemon: daemon.to_string(),
            why: rejection_of(accepts, &offer.text(), &refusal),
        })
}

/// The typed rejection `refusal` is, which [`daemon_api_contract::negotiate`]
/// always makes of the API's own; a refusal of another kind (none is made)
/// reads as an offer the daemon does not take.
fn rejection_of(
    accepts: &[daemon_proto::v1::PackageRange],
    offered: &str,
    refusal: &daemon_api_contract::ApiRefusal,
) -> daemon_api_contract::ApiRejection {
    match daemon_api_contract::rejection_of(&refusal.refusal) {
        Some(daemon_api_contract::Rejection::Api(why)) => why,
        _ => daemon_api_contract::ApiRejection::ClientRevisionUnoffered {
            offered: offered.to_string(),
            accepts: daemon_proto::accepts_text(accepts),
        },
    }
}

/// A session's call (its MCP server, and any client run as a child of a
/// session) meets the serving daemon connect-only (owner, 2026-12-03): no
/// daemon is drained or replaced for its build. It never ends or replaces
/// one, idle or busy. Of the same stamp, it is used. Otherwise the daemon is
/// asked what it `accepts` (owner rulings 2026-12-04, O3/O4): one that agrees
/// to the `offer` the call carries serves it, whatever either stamp
/// ([`Reconciled::Permitted`]). Any other refuses the call
/// ([`SkewError::Unaccepted`], exit 48).
pub async fn reconcile_session<A: DaemonApi>(
    api: &A,
    own: &str,
    daemon: &str,
    offer: &daemon_proto::Packages,
) -> Result<Reconciled, SkewError> {
    if own == daemon {
        return Ok(Reconciled::Same);
    }
    let request = daemon_proto::v1::GetDaemonRequest {
        name: "daemon".to_string(),
    };
    let found = api.get_daemon(request).await.map_err(SkewError::Call)?;
    accepted(own, daemon, &found.accepts, offer)
}

impl fmt::Display for SkewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for SkewError {}

impl Diagnostic for SkewError {
    fn code(&self) -> &str {
        match self {
            SkewError::Unaccepted { .. } => code!("version-skew"),
            SkewError::Call(called) => called.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            SkewError::Unaccepted { own, daemon, why } => {
                let said = |key: &str| {
                    why.args()
                        .into_iter()
                        .find(|(name, _)| *name == key)
                        .map_or_else(|| "".into(), |(_, arg)| arg)
                };
                vec![
                    ("own", own.as_str().into()),
                    ("daemon", daemon.as_str().into()),
                    ("why", why.code().into()),
                    (
                        "package",
                        match why {
                            daemon_api_contract::ApiRejection::ClientRevisionUnoffered {
                                ..
                            } => said("offered"),
                            _ => said("package"),
                        },
                    ),
                    ("accepts", said("accepts")),
                ]
            }
            SkewError::Call(called) => called.args(),
        }
    }
}

/// A daemon that does not accept the client's offer is a decline (exit 48); a
/// call that failed is a failure.
impl ExitClass for SkewError {
    fn exit(&self) -> Exit {
        match self {
            SkewError::Unaccepted { .. } => Exit::REFUSED,
            SkewError::Call(_) => Exit::FAILED,
        }
    }
}

/// Why a client's call came to nothing: refused (its typed refusal, in
/// its own crate's words, a decline), or the call failed.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    Refused(daemon_api_contract::Rejection),
    Call(Called),
    /// No daemon could be called: none started, or the one serving declined.
    Unreached(daemon_ports::Unreached),
}

impl CallError {
    /// What an aggregate launch refusal holds, each said as it would be alone,
    /// in check order and then the plan's fatal findings (owner ruling
    /// 2026-11-21): for the command line to list beside the summary. None for
    /// any other error.
    pub fn refusals(&self) -> Vec<Box<dyn Diagnostic>> {
        match self {
            CallError::Refused(daemon_api_contract::Rejection::Runs(
                aggregate @ runs::RunRejection::LaunchRefused { .. },
            )) => aggregate
                .refusals()
                .into_iter()
                .map(|refusal| Box::new(refusal) as Box<dyn Diagnostic>)
                .chain(
                    aggregate
                        .findings()
                        .into_iter()
                        .map(|finding| Box::new(finding) as Box<dyn Diagnostic>),
                )
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl From<Called> for CallError {
    fn from(called: Called) -> CallError {
        let rejection = match &called {
            Called::Refused { refusal, .. } => {
                daemon_api_contract::rejection_of(&refusal.clone().into())
            }
            _ => None,
        };
        match rejection {
            Some(rejection) => CallError::Refused(rejection),
            None => CallError::Call(called),
        }
    }
}

/// A full name a command gave that is not taken, said as the diagnostic it
/// is (its code and its args, in this program's own catalog's words).
pub(crate) fn diagnosed(refused: library_api::NameRefused) -> Called {
    Called::Diagnosed {
        code: refused.code().to_string(),
        args: refused
            .args()
            .into_iter()
            .map(|(name, arg)| {
                let value = match arg {
                    Arg::Str(text) => text,
                    _ => String::new(),
                };
                (name.to_string(), value)
            })
            .collect(),
    }
}

/// `parent` followed by `under` as a read or write's target; a full name
/// in another project, refused (`library_api::names::join`).
pub(crate) fn joined(parent: &str, under: &str) -> Result<String, Called> {
    library_api::names::join(parent, under).map_err(diagnosed)
}

/// The session `text` names: a harp is `project`'s session by it; a full
/// name (`projects/<p>/sessions/<harp>`, as `session list` prints it) is
/// itself, in any project (a full name is unambiguous; the same reading
/// `Caller::target` gives it), refused where it is not a session's name.
/// `session show` and `transcript show` take a session so.
pub(crate) fn session_named(project: &str, text: &str) -> Result<String, Called> {
    if !text.contains('/') {
        return Ok(format!("{project}/sessions/{text}"));
    }
    sessions::SessionName::parse(text)
        .map(|name| name.to_string())
        .map_err(|_| {
            diagnosed(library_api::NameRefused::Malformed {
                name: text.to_string(),
            })
        })
}

/// [`session_named`] where the session must be in `project` (`session
/// remove`: destroying is never done in a project the command does not act
/// on); a full name in another project is refused naming both.
pub(crate) fn session_in(project: &str, text: &str) -> Result<String, Called> {
    let name = session_named(project, text)?;
    let found = name.split("/sessions/").next().unwrap_or_default();
    match found == project {
        true => Ok(name),
        false => Err(diagnosed(library_api::NameRefused::ForeignProject {
            name: text.to_string(),
            project: found.to_string(),
            acting: project.to_string(),
        })),
    }
}

/// The agent a run names, as a person types it ([`library_api::names::agent_text`]).
pub(crate) fn agent_named(parent: &str, text: &str) -> Result<String, Called> {
    library_api::names::agent_text(parent, text).map_err(diagnosed)
}

/// The profile a run names, as a person types it ([`library_api::names::profile_text`]).
pub(crate) fn profile_named(parent: &str, text: &str) -> Result<String, Called> {
    library_api::names::profile_text(parent, text).map_err(diagnosed)
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for CallError {}

impl Diagnostic for CallError {
    fn code(&self) -> &str {
        match self {
            CallError::Refused(daemon_api_contract::Rejection::Api(api)) => api.code(),
            CallError::Refused(daemon_api_contract::Rejection::Sessions(ours)) => ours.code(),
            CallError::Refused(daemon_api_contract::Rejection::Projects(ours)) => ours.code(),
            CallError::Refused(daemon_api_contract::Rejection::Removal(removal)) => removal.code(),
            CallError::Refused(daemon_api_contract::Rejection::Runs(ran)) => ran.code(),
            CallError::Refused(daemon_api_contract::Rejection::Trust(trust)) => trust.code(),
            CallError::Refused(daemon_api_contract::Rejection::Library(library)) => library.code(),
            CallError::Refused(
                daemon_api_contract::Rejection::LibraryRead(read)
                | daemon_api_contract::Rejection::FatalFindings(read)
                | daemon_api_contract::Rejection::Launch(read),
            ) => read.code(),
            CallError::Call(called) => called.code(),
            CallError::Unreached(unreached) => unreached.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CallError::Refused(daemon_api_contract::Rejection::Api(api)) => api.args(),
            CallError::Refused(daemon_api_contract::Rejection::Sessions(ours)) => ours.args(),
            CallError::Refused(daemon_api_contract::Rejection::Projects(ours)) => ours.args(),
            CallError::Refused(daemon_api_contract::Rejection::Removal(removal)) => removal.args(),
            CallError::Refused(daemon_api_contract::Rejection::Runs(ran)) => ran.args(),
            CallError::Refused(daemon_api_contract::Rejection::Trust(trust)) => trust.args(),
            CallError::Refused(daemon_api_contract::Rejection::Library(library)) => library.args(),
            CallError::Refused(
                daemon_api_contract::Rejection::LibraryRead(read)
                | daemon_api_contract::Rejection::FatalFindings(read)
                | daemon_api_contract::Rejection::Launch(read),
            ) => read.args(),
            CallError::Call(called) => called.args(),
            CallError::Unreached(unreached) => unreached.args(),
        }
    }
}

/// A refusal is a decline (48), as is a daemon this client may not use; a
/// call that failed, or a daemon that could not be started, a failure (32).
impl ExitClass for CallError {
    fn exit(&self) -> Exit {
        match self {
            // Refused over the plan's fatal findings (step 10c U10): 21.
            CallError::Refused(daemon_api_contract::Rejection::FatalFindings(_)) => {
                Exit::FATAL_FINDINGS
            }
            CallError::Refused(_) | CallError::Unreached(daemon_ports::Unreached::Declined(_)) => {
                Exit::REFUSED
            }
            CallError::Call(_)
            | CallError::Unreached(
                daemon_ports::Unreached::NotStarted { .. } | daemon_ports::Unreached::Exited { .. },
            ) => Exit::FAILED,
        }
    }
}

/// `daemon stop`: ask the daemon to stop (S12), refused while it hosts live
/// runs unless `even_if_live`.
pub async fn stop<A: DaemonApi>(
    api: &A,
    even_if_live: bool,
) -> Result<daemon_proto::v1::Daemon, CallError> {
    let request = daemon_proto::v1::StopDaemonRequest {
        name: "daemon".to_string(),
        even_if_live,
        ..daemon_proto::v1::StopDaemonRequest::default()
    };
    Ok(api.stop_daemon(request).await?)
}

/// Register-or-recheck the client's project (owner, 2026-11-12): what the
/// daemon names it, or why it refused.
pub async fn resolve<A: DaemonApi>(
    api: &A,
    request: daemon_proto::v1::ResolveProjectRequest,
) -> Result<daemon_proto::v1::Project, CallError> {
    Ok(api.resolve_project(request).await?)
}

/// One value of every diagnostic here.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(SkewError::Unaccepted {
        own: "0.2.0+b".to_string(),
        daemon: "0.1.0+a".to_string(),
        why: daemon_api_contract::ApiRejection::ClientRevisionNewer {
            package: "ctxloom.sessions.v2".to_string(),
            current: 1,
            accepts: "ctxloom.v1-v2, ctxloom.sessions.v1".to_string(),
        },
    })]
}

#[cfg(test)]
#[path = "client.test.rs"]
mod tests;
