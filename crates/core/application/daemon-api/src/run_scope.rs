//! What a container run's own bearer may ask of the daemon (design 8.1): a
//! CONST table of the RPCs of the `Ctxloom` service a run may call, deny by
//! default. Every RPC not named here, a destroy, a stop, a seal-key verb, a
//! list across sessions, answers `daemon-api-outside-run-scope`
//! (permission-denied status) to a run's bearer.
//!
//! The table is the source. It names an RPC, not who it addresses: the
//! per-request judgements (a run reads its OWN session and its OWN children,
//! messages its owner or an own child, closes own children only) are the
//! use cases', made over the run's recorded facts. `WatchTop` is the run's
//! own subtree's: the daemon sets the watch's requester from the run's
//! credential, and the watch holds that session and its descendants only.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_proto::v1;

/// The path every RPC of the `Ctxloom` service has as a prefix, in each of
/// the two packages it is served in.
const SERVICE_PATHS: [&str; 2] = ["/ctxloom.v1.Ctxloom/", "/ctxloom.v2.CtxloomService/"];

/// The RPCs a run may call, by their name in `ctxloom.v1.Ctxloom`.
pub const RUN_SCOPED: &[&str] = &[
    "GetDaemon",
    "GetSession",
    "GetTranscript",
    "WatchSession",
    "SendMessage",
    "CreateApproval",
    "GetApproval",
    "WaitApproval",
    "DeliverHookContext",
    "RedeliverContext",
    "CloseSession",
    "GetProject",
    "ResolveProject",
    "GetTrust",
    "GetTreeState",
    "WatchTop",
];

/// Whether a run's bearer may call the RPC `rpc` (its name, or its full
/// gRPC path `/ctxloom.v1.Ctxloom/<name>`).
pub fn run_scoped(rpc: &str) -> bool {
    let name = match SERVICE_PATHS.iter().find_map(|path| rpc.strip_prefix(path)) {
        Some(name) => name,
        None if rpc.contains('/') => return false,
        None => rpc,
    };
    RUN_SCOPED.contains(&name)
}

/// A run's bearer called the RPC `rpc`, which is not on the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideRunScope {
    pub rpc: String,
}

impl OutsideRunScope {
    /// The refusal as a notice: its code, its args and its en-US text.
    pub fn notice(&self) -> v1::Notice {
        v1::Notice {
            code: self.code().to_string(),
            args: run_control::client::flat_args(self),
            text: self.to_string(),
        }
    }
}

impl fmt::Display for OutsideRunScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for OutsideRunScope {}

impl Diagnostic for OutsideRunScope {
    fn code(&self) -> &str {
        code!("outside-run-scope")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("rpc", self.rpc.as_str().into())]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(OutsideRunScope {
        rpc: "StopDaemon".to_string(),
    })]
}

#[cfg(test)]
#[path = "run_scope.test.rs"]
mod tests;
