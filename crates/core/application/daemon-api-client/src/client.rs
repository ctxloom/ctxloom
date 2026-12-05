//! The command-side stamp reconcile (M3, owner 2026-11-12), beside the
//! daemon's admission by revision (`daemon_api::admit`, `Client.speaks` against
//! `Daemon.accepts`, floor = current), which this does not replace.
//!
//! [`reconcile`] is a command's: a client whose full versionator stamp is not
//! the serving daemon's asks the daemon (`GetDaemon`) whether it hosts live
//! runs. None: it stops that daemon (`StopDaemon`) and starts its own. Some:
//! it is refused (`daemon-api-client-version-skew`, naming both stamps and what
//! it hosts), a decline whose fix is `ctxloom daemon stop`, whichever stamp is
//! newer (owner, OD-61/OD-62: nothing hands a daemon's work to another
//! build's). [`reconcile_session`] is a session's MCP server's: it never ends
//! what a daemon hosts, and it goes by `Daemon.accepts`, not by the stamp.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_ports::{Called, DaemonApi};
use exit_code::{Exit, ExitClass};
/// The one semver "newer" (run-ports'), which the hook's hold
/// (`run_ports::up_to_date`) and a command's flush (`command_flushes`) judge
/// by. Neither [`reconcile`] nor [`reconcile_session`] compares versions.
pub use run_ports::newer;

/// What the client does with the daemon it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciled {
    /// The same stamp: it uses the daemon without asking it anything.
    Same,
    /// A session's call of an older version than the daemon's: it uses the
    /// daemon as it is, which admits it (and says so) and is never asked
    /// anything.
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
    /// Another stamp, that the client may not stop: hosting live runs
    /// (`harps`), or, for a caller that never stops a daemon (OD-3, a
    /// session's MCP server), neither older nor newer than it (the same
    /// version built otherwise, or a stamp of no shape). Its call is
    /// refused, naming both stamps.
    Mismatch {
        own: String,
        daemon: String,
        harps: Vec<String>,
    },
}

/// A command's reconcile of its stamp `own` with the serving daemon's,
/// `daemon`, through `api` (that daemon's): any other stamp stops a daemon that
/// hosts nothing ([`Reconciled::Stopped`]) and is refused by one that hosts
/// runs ([`SkewError::Mismatch`]).
pub async fn reconcile<A: DaemonApi>(
    api: &A,
    own: &str,
    daemon: &str,
) -> Result<Reconciled, SkewError> {
    if own == daemon {
        return Ok(Reconciled::Same);
    }
    let request = daemon_proto::v1::GetDaemonRequest {
        name: "daemon".to_string(),
    };
    let found = api.get_daemon(request).await.map_err(SkewError::Call)?;
    stop_if_idle(api, own, daemon, found).await
}

/// The daemon `found` (stamp `daemon`), of another stamp than the client's
/// `own`: stopped when it hosts nothing, else the client is refused.
async fn stop_if_idle<A: DaemonApi>(
    api: &A,
    own: &str,
    daemon: &str,
    found: daemon_proto::v1::Daemon,
) -> Result<Reconciled, SkewError> {
    let busy = |harps: Vec<String>| SkewError::Mismatch {
        own: own.to_string(),
        daemon: daemon.to_string(),
        harps,
    };
    if !found.runs.is_empty() {
        return Err(busy(found.runs.into_iter().map(|run| run.harp).collect()));
    }
    let stop = daemon_proto::v1::StopDaemonRequest {
        name: found.name,
        ..daemon_proto::v1::StopDaemonRequest::default()
    };
    match api.stop_daemon(stop).await {
        Ok(_) => Ok(Reconciled::Stopped),
        // A run started between the two calls.
        Err(called) => match called.refusal::<daemon_proto::v1::DaemonHosting>() {
            Some(hosting) => Err(busy(hosting.harps)),
            None => Err(SkewError::Call(called)),
        },
    }
}

/// OD-3 (owner, 2026-11-13, 2026-11-14: "don't stop the daemon, stop new
/// invocations against the old daemon with an appropriate error message";
/// OD-61/OD-62, 2026-11-15: no daemon is drained for its version), as a
/// session's call (its MCP server) meets the serving daemon. It never ends
/// what a daemon hosts. Of the same stamp, it is used. Otherwise the daemon
/// is asked what it `accepts` (owner rulings 2026-12-04, O3/O4): one that
/// admits the packages the call `speaks` serves it, whatever either stamp
/// ([`Reconciled::Permitted`]). One that cannot, because the call speaks a
/// NEWER package than it serves, is asked to stop if it hosts nothing (never
/// `even_if_live`), so the caller starts its own and its call goes there; one
/// that hosts runs (or refuses the stop for them) refuses the call
/// ([`SkewError::Mismatch`]). A call below the daemon's floor is refused
/// whatever the daemon hosts: a newer daemon is never replaced by an older
/// client's.
pub async fn reconcile_session<A: DaemonApi>(
    api: &A,
    own: &str,
    daemon: &str,
    speaks: &[String],
) -> Result<Reconciled, SkewError> {
    if own == daemon {
        return Ok(Reconciled::Same);
    }
    let request = daemon_proto::v1::GetDaemonRequest {
        name: "daemon".to_string(),
    };
    let found = api.get_daemon(request).await.map_err(SkewError::Call)?;
    let Err(refused) = daemon_api_contract::admit(&found.accepts, speaks) else {
        return Ok(Reconciled::Permitted);
    };
    if refused
        .refusal
        .to_msg::<daemon_proto::v1::ClientRevisionNewer>()
        .is_err()
    {
        return Err(SkewError::Mismatch {
            own: own.to_string(),
            daemon: daemon.to_string(),
            harps: Vec::new(),
        });
    }
    stop_if_idle(api, own, daemon, found).await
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
            SkewError::Mismatch { .. } => code!("version-skew"),
            SkewError::Call(called) => called.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            SkewError::Mismatch { own, daemon, harps } => vec![
                ("own", own.as_str().into()),
                ("daemon", daemon.as_str().into()),
                (
                    "harps",
                    match harps.is_empty() {
                        true => "nothing".into(),
                        false => harps.join(", ").into(),
                    },
                ),
            ],
            SkewError::Call(called) => called.args(),
        }
    }
}

/// A daemon of another version is a decline (exit 48); a call that failed
/// is a failure.
impl ExitClass for SkewError {
    fn exit(&self) -> Exit {
        match self {
            SkewError::Mismatch { .. } => Exit::REFUSED,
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
            Called::Refused { refusal, .. } => daemon_api_contract::rejection_of(refusal),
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
            CallError::Refused(daemon_api_contract::Rejection::Removal(removal)) => removal.code(),
            CallError::Refused(daemon_api_contract::Rejection::Runs(ran)) => ran.code(),
            CallError::Refused(daemon_api_contract::Rejection::Trust(trust)) => trust.code(),
            CallError::Refused(daemon_api_contract::Rejection::Approvals(asked)) => asked.code(),
            CallError::Refused(daemon_api_contract::Rejection::Library(library)) => library.code(),
            CallError::Refused(
                daemon_api_contract::Rejection::LibraryRead(read)
                | daemon_api_contract::Rejection::FatalFindings(read),
            ) => read.code(),
            CallError::Call(called) => called.code(),
            CallError::Unreached(unreached) => unreached.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CallError::Refused(daemon_api_contract::Rejection::Api(api)) => api.args(),
            CallError::Refused(daemon_api_contract::Rejection::Sessions(ours)) => ours.args(),
            CallError::Refused(daemon_api_contract::Rejection::Removal(removal)) => removal.args(),
            CallError::Refused(daemon_api_contract::Rejection::Runs(ran)) => ran.args(),
            CallError::Refused(daemon_api_contract::Rejection::Trust(trust)) => trust.args(),
            CallError::Refused(daemon_api_contract::Rejection::Approvals(asked)) => asked.args(),
            CallError::Refused(daemon_api_contract::Rejection::Library(library)) => library.args(),
            CallError::Refused(
                daemon_api_contract::Rejection::LibraryRead(read)
                | daemon_api_contract::Rejection::FatalFindings(read),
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
    vec![Box::new(SkewError::Mismatch {
        own: "0.2.0+b".to_string(),
        daemon: "0.1.0+a".to_string(),
        harps: vec!["brisk-copper-moth".to_string()],
    })]
}

#[cfg(test)]
#[path = "client.test.rs"]
mod tests;
