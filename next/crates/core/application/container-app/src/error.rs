//! What these commands fail with that no port or rule says already.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// What reaches the person, whoever made it.
pub type Failure = Box<dyn Diagnostic>;

/// A diagnostic of any crate, as a failure.
pub fn boxed(d: impl Diagnostic + 'static) -> Failure {
    Box::new(d)
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppError {
    /// The runtime that was asked for is not one of those that are installed.
    RuntimeNotInstalled { runtime: String },
    /// The agent's program does not run in the image that was built for it: the image is too old for it, or lacks what it needs.
    ProgramDoesNotRun {
        program: String,
        image: String,
        why: String,
    },
    /// There is no image of ctxloom's to make the box of the check from.
    NoImage { runtime: String },
    /// A start in a container needs the image of the agent's program, and ctxloom has none for it: nothing is built for a start.
    NoAgentImage {
        program: String,
        runtime: String,
        command: String,
    },
    /// An agent in a container runs on podman alone: docker passes the person's proxy settings into every box, which the way out of the
    /// box must not have.
    AgentNeedsPodman { runtime: String },
    /// A start in a container needs the person's login in the environment of the command, and it is not there. Only its name is said.
    NoToken { variable: String, program: String },
    /// The proxy's box did not say that it was ready: `last` is the last of what it said.
    WayDidNotStart { proxy: String, last: String },
    /// The box that asks the proxy for tunnels did not end well and say that it was done: what it did not say cannot be told from a refusal.
    WayBoxDidNotFinish { proxy: String },
    /// A box of the check's attempts at the machine did not end well and say that it was done: what it did not say cannot be told from a
    /// refusal. `which` is the box's part in the check (wall, open, hole).
    WallBoxDidNotFinish { which: String },
    /// The proxy has no record of any request of the check: it was not asked, or it is dead; silence is no refusal.
    WayNoRecord { proxy: String },
    /// Names that the control reached and the wall did not, that the proxy's own record does not say it refused.
    WayUnrecorded { proxy: String, names: String },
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
            AppError::RuntimeNotInstalled { .. } => code!("runtime-not-installed"),
            AppError::ProgramDoesNotRun { .. } => code!("program-does-not-run"),
            AppError::NoImage { .. } => code!("no-image"),
            AppError::NoAgentImage { .. } => code!("no-agent-image"),
            AppError::AgentNeedsPodman { .. } => code!("agent-needs-podman"),
            AppError::NoToken { .. } => code!("no-token"),
            AppError::WayDidNotStart { .. } => code!("way-did-not-start"),
            AppError::WayBoxDidNotFinish { .. } => code!("way-box-did-not-finish"),
            AppError::WayNoRecord { .. } => code!("way-no-record"),
            AppError::WallBoxDidNotFinish { .. } => code!("wall-box-did-not-finish"),
            AppError::WayUnrecorded { .. } => code!("way-unrecorded"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            AppError::RuntimeNotInstalled { runtime }
            | AppError::NoImage { runtime }
            | AppError::AgentNeedsPodman { runtime } => {
                vec![("runtime", runtime.as_str().into())]
            }
            AppError::ProgramDoesNotRun {
                program,
                image,
                why,
            } => vec![
                ("program", program.as_str().into()),
                ("image", image.as_str().into()),
                ("why", why.as_str().into()),
            ],
            AppError::NoAgentImage {
                program,
                runtime,
                command,
            } => vec![
                ("program", program.as_str().into()),
                ("runtime", runtime.as_str().into()),
                ("command", command.as_str().into()),
            ],
            AppError::NoToken { variable, program } => vec![
                ("variable", variable.as_str().into()),
                ("program", program.as_str().into()),
            ],
            AppError::WayDidNotStart { proxy, last } => vec![
                ("proxy", proxy.as_str().into()),
                ("last", last.as_str().into()),
            ],
            AppError::WayBoxDidNotFinish { proxy } | AppError::WayNoRecord { proxy } => {
                vec![("proxy", proxy.as_str().into())]
            }
            AppError::WallBoxDidNotFinish { which } => vec![("which", which.as_str().into())],
            AppError::WayUnrecorded { proxy, names } => vec![
                ("proxy", proxy.as_str().into()),
                ("names", names.as_str().into()),
            ],
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(AppError::RuntimeNotInstalled {
            runtime: "docker".into(),
        }),
        Box::new(AppError::ProgramDoesNotRun {
            program: "a-program".into(),
            image: "ctxloom-next-a-program:own".into(),
            why: "a-program: error while loading shared libraries: libc.so.6".into(),
        }),
        Box::new(AppError::NoImage {
            runtime: "podman".into(),
        }),
        Box::new(AppError::NoAgentImage {
            program: "a-program".into(),
            runtime: "podman".into(),
            command: "ctxloom-next container build --program a-program".into(),
        }),
        Box::new(AppError::AgentNeedsPodman {
            runtime: "docker".into(),
        }),
        Box::new(AppError::NoToken {
            variable: "A_PROGRAM_TOKEN".into(),
            program: "a-program".into(),
        }),
        Box::new(AppError::WayDidNotStart {
            proxy: "smokescreen".into(),
            last: "bind: cannot assign requested address".into(),
        }),
        Box::new(AppError::WayBoxDidNotFinish {
            proxy: "smokescreen".into(),
        }),
        Box::new(AppError::WallBoxDidNotFinish {
            which: "wall".into(),
        }),
        Box::new(AppError::WayNoRecord {
            proxy: "smokescreen".into(),
        }),
        Box::new(AppError::WayUnrecorded {
            proxy: "smokescreen".into(),
            names: "127.0.0.1, localhost".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
