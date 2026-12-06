//! The faults of the command line itself.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CliFault {
    /// The answer could not be written out.
    Output { ext_err_txt: String },
    /// A notice, not a failure: no agent token is exported, so delegated
    /// agents cannot authenticate (init guides her to mint one).
    TokenNotExported,
    /// The runtime question when containers are offered. Not a failure: the
    /// words init asks with, so they are in the catalog like the rest.
    RuntimeQuestion { choices: String },
    /// The runtime question when only host is offered.
    RuntimeQuestionHostOnly,
    /// A notice, not a failure: why the container runtimes are not offered
    /// (the doctor --check container's own diagnostic).
    RuntimeContainersAbsent { reason: String },
    /// `--engine` names an engine this build does not know.
    UnknownEngine { engine: String, known: String },
    /// `--engine` asked of a project that is there already: the engine is
    /// recorded only while scaffolding it.
    EngineNotApplied { engine: String },
    /// `--runtime` asked for a container runtime and the doctor --check container
    /// fails on this machine: refused.
    RuntimeContainerUnavailable { runtime: String, reason: String },
    /// The doctor's report holds problems: `failed` rows failed, `warned`
    /// warned (and `--strict` counts those).
    DoctorFound { failed: usize, warned: usize },
    /// A notice, not a failure: a remote the setup could not add, and why.
    RemoteNotAdded {
        remote: String,
        url: String,
        cause: Report,
    },
    /// A warning, not a failure: init bound the project, but taskloom was
    /// not there to release the root's stale binding, which stays.
    StaleBindingNotReleased { cause: Report },
    /// A notice, not a failure: a profile or agent the setup could not
    /// create, and why.
    NotCreated {
        kind: String,
        name: String,
        cause: Report,
    },
}

impl fmt::Display for CliFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for CliFault {
    fn code(&self) -> &str {
        match self {
            CliFault::Output { .. } => code!("output"),
            CliFault::UnknownEngine { .. } => code!("unknown-engine"),
            CliFault::EngineNotApplied { .. } => code!("engine-not-applied"),
            CliFault::TokenNotExported => code!("token-not-exported"),
            CliFault::RuntimeQuestion { .. } => code!("runtime-question"),
            CliFault::RuntimeQuestionHostOnly => code!("runtime-question-host-only"),
            CliFault::RuntimeContainersAbsent { .. } => code!("runtime-containers-absent"),
            CliFault::RuntimeContainerUnavailable { .. } => {
                code!("runtime-container-unavailable")
            }
            CliFault::DoctorFound { .. } => code!("doctor-found"),
            CliFault::RemoteNotAdded { .. } => code!("remote-not-added"),
            CliFault::NotCreated { .. } => code!("not-created"),
            CliFault::StaleBindingNotReleased { .. } => code!("stale-binding-not-released"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CliFault::Output { ext_err_txt } => vec![("ext_err_txt", ext_err_txt.as_str().into())],
            CliFault::UnknownEngine { engine, known } => vec![
                ("engine", engine.as_str().into()),
                ("known", known.as_str().into()),
            ],
            CliFault::EngineNotApplied { engine } => vec![("engine", engine.as_str().into())],
            CliFault::TokenNotExported => vec![
                (
                    "variables",
                    "CLAUDE_CODE_OAUTH_TOKEN or ANTHROPIC_API_KEY".into(),
                ),
                ("export", "CLAUDE_CODE_OAUTH_TOKEN".into()),
                ("command", "claude setup-token".into()),
            ],
            CliFault::RuntimeQuestion { choices } => vec![("choices", choices.as_str().into())],
            CliFault::RuntimeQuestionHostOnly => Vec::new(),
            CliFault::RuntimeContainersAbsent { reason } => {
                vec![("reason", reason.as_str().into())]
            }
            CliFault::RuntimeContainerUnavailable { runtime, reason } => vec![
                ("runtime", runtime.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
            CliFault::DoctorFound { failed, warned } => vec![
                ("failed", Arg::from(*failed as u64)),
                ("warned", Arg::from(*warned as u64)),
            ],
            CliFault::RemoteNotAdded { remote, url, cause } => vec![
                ("remote", remote.as_str().into()),
                ("url", url.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            CliFault::NotCreated { kind, name, cause } => vec![
                ("kind", kind.as_str().into()),
                ("name", name.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            CliFault::StaleBindingNotReleased { cause } => vec![("cause", Arg::nested(cause))],
        }
    }

    fn severity(&self) -> coded_diagnostic::Severity {
        match self {
            CliFault::StaleBindingNotReleased { .. } => coded_diagnostic::Severity::Warn,
            _ => coded_diagnostic::Severity::Error,
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every fault, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(CliFault::Output {
            ext_err_txt: "broken pipe".to_string(),
        }),
        Box::new(CliFault::UnknownEngine {
            engine: "bogus".to_string(),
            known: "claude-code, mock".to_string(),
        }),
        Box::new(CliFault::EngineNotApplied {
            engine: "mock".to_string(),
        }),
        Box::new(CliFault::TokenNotExported),
        Box::new(CliFault::RuntimeQuestion {
            choices: "host, container-rootless or container-rootful".to_string(),
        }),
        Box::new(CliFault::RuntimeQuestionHostOnly),
        Box::new(CliFault::RuntimeContainersAbsent {
            reason: "no container runtime is reachable".to_string(),
        }),
        Box::new(CliFault::RuntimeContainerUnavailable {
            runtime: "container-rootless".to_string(),
            reason: "no container runtime is reachable".to_string(),
        }),
        Box::new(CliFault::DoctorFound {
            failed: 1,
            warned: 2,
        }),
        Box::new(CliFault::RemoteNotAdded {
            remote: "origin".to_string(),
            url: "file:///srv/r.git".to_string(),
            cause: Report::of(&CliFault::TokenNotExported),
        }),
        Box::new(CliFault::NotCreated {
            kind: "agent".to_string(),
            name: "dev".to_string(),
            cause: Report::of(&CliFault::TokenNotExported),
        }),
        Box::new(CliFault::StaleBindingNotReleased {
            cause: Report::of(&CliFault::TokenNotExported),
        }),
    ]
}

#[cfg(test)]
#[path = "fault.test.rs"]
mod tests;
