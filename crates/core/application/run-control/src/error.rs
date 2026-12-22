//! Why a command's run did not answer: the client's half of the run's errors.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};
use exit_code::{Exit, ExitClass};
use run_ports::LockError;

#[derive(Debug)]
pub enum RunControlError {
    /// The session's lock could not be taken (rulings 86, 92, defect 1):
    /// another process holds it, or the file cannot be made.
    Lock(LockError),
    /// The run's session could not be made: the reason.
    Session { reason: String },
    /// The engine's command could not be started.
    NotStarted { detail: String },
    /// The run answered with nothing.
    EmptyAnswer,
    /// The run the daemon hosted ended in this (U4, T7): its diagnostic as
    /// the daemon said it (code and args), the exit it ends the command
    /// with, and an aggregate refusal's refusals, in check order.
    Hosted(Box<HostedEnd>),
    /// The run's engine was killed by a signal nobody asked ctxloom to stop
    /// it with: the run's end names it, and no host diagnosed it.
    EngineKilled { signal: i32 },
    /// The run ended in a failure nobody diagnosed (its host was lost): the
    /// status it ended with, which the command exits with, and the cause the
    /// end recorded, if it did (a word the catalog names; empty: none).
    Undiagnosed { exit: Exit, cause: String },
    /// No daemon could be called to host the run (S16): none could be
    /// started, or the one serving is not this client's to use.
    Unreached(daemon_ports::Unreached),
    /// The daemon hosting the run did not answer as it should (the stream
    /// broke: the daemon is gone, S8(a): a one-shot is not run again).
    Called(Box<daemon_ports::Called>),
    /// A signal asked ctxloom to stop while the run went on (ruling 114): the
    /// engine was stopped, the run's end recorded, and the process exits with
    /// `status`, the one a shell gives a process `signal` ended.
    Stopped { signal: String, status: u8 },
}

/// How a hosted run ended, as its daemon said it (U4): the diagnostic, the
/// exit, and the refusals an aggregate refusal holds.
#[derive(Clone, Debug, PartialEq)]
pub struct HostedEnd {
    pub report: Report,
    pub exit: Exit,
    pub refusals: Vec<Report>,
}

/// What a run's end is said from, on the wire ([`crate::client::end_of`]): a
/// diagnostic with the exit its command ends with and the refusals an
/// aggregate refusal holds, each said as the run's single refusal would be
/// (rulings 73, 73b); none for any other error.
pub trait EndedBy: Diagnostic + ExitClass + fmt::Display {
    fn refusals(&self) -> Vec<Box<dyn Diagnostic>>;
}

impl ExitClass for RunControlError {
    /// How a command this ends exits: what the daemon said for a run it
    /// hosted, refused (48) for a daemon that declined or refused the call
    /// and for a lock another process holds, the signal for a run a signal
    /// stopped or whose engine one killed (128 plus its number), failed (32)
    /// otherwise.
    fn exit(&self) -> Exit {
        match self {
            RunControlError::Hosted(hosted) => hosted.exit,
            RunControlError::Undiagnosed { exit, .. } => *exit,
            RunControlError::Unreached(daemon_ports::Unreached::Declined(_)) => Exit::REFUSED,
            RunControlError::Called(called)
                if matches!(**called, daemon_ports::Called::Refused { .. }) =>
            {
                Exit::REFUSED
            }
            RunControlError::Stopped { status, .. } => Exit::signal(signal_number(*status)),
            RunControlError::EngineKilled { signal } => u8::try_from(*signal)
                .map_or(Exit::FAILED, |number| Exit::signal(number.clamp(1, 127))),
            // Held by another process: the session is live (ruling 152); a
            // lock file not made is a failure, below.
            RunControlError::Lock(LockError::Held(_)) => Exit::REFUSED,
            _ => Exit::FAILED,
        }
    }
}

/// The number of the signal a shell's `status` (128 plus it) names, kept in
/// 1..=127.
fn signal_number(status: u8) -> u8 {
    status.saturating_sub(128).max(1)
}

impl EndedBy for RunControlError {
    fn refusals(&self) -> Vec<Box<dyn Diagnostic>> {
        match self {
            RunControlError::Hosted(hosted) => hosted
                .refusals
                .iter()
                .map(|refusal| Box::new(refusal.clone()) as Box<dyn Diagnostic>)
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for RunControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for RunControlError {
    fn code(&self) -> &str {
        match self {
            RunControlError::Hosted(hosted) => hosted.report.code(),
            RunControlError::Unreached(unreached) => unreached.code(),
            RunControlError::Called(called) => called.code(),
            RunControlError::Lock(_) => code!("lock"),
            RunControlError::Session { .. } => code!("session"),
            RunControlError::NotStarted { .. } => code!("not-started"),
            RunControlError::EmptyAnswer => code!("empty-answer"),
            RunControlError::Stopped { .. } => code!("stopped"),
            RunControlError::EngineKilled { .. } => code!("engine-killed"),
            RunControlError::Undiagnosed { .. } => code!("undiagnosed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RunControlError::Hosted(hosted) => hosted.report.args(),
            RunControlError::Unreached(unreached) => unreached.args(),
            RunControlError::Called(called) => called.args(),
            RunControlError::EmptyAnswer => Vec::new(),
            RunControlError::Lock(error) => vec![("reason", Arg::nested(error.report()))],
            RunControlError::Session { reason } => vec![("reason", reason.as_str().into())],
            RunControlError::NotStarted { detail } => vec![("detail", detail.as_str().into())],
            RunControlError::Stopped { signal, .. } => vec![("signal", signal.as_str().into())],
            RunControlError::EngineKilled { signal } => {
                vec![("signal", runs::signal_text(*signal).into())]
            }
            RunControlError::Undiagnosed { exit, cause } => vec![
                ("status", exit.code(true).to_string().into()),
                ("cause", cause.as_str().into()),
            ],
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error that is this crate's own, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(RunControlError::Lock(LockError::Held(Report::new(
            "file-lock-timeout",
        )))),
        Box::new(RunControlError::Session {
            reason: "unavailable".to_string(),
        }),
        Box::new(RunControlError::NotStarted {
            detail: "claude: not found".to_string(),
        }),
        Box::new(RunControlError::EmptyAnswer),
        Box::new(RunControlError::Stopped {
            signal: "SIGTERM".to_string(),
            status: 143,
        }),
        Box::new(RunControlError::EngineKilled { signal: 9 }),
        Box::new(RunControlError::Undiagnosed {
            exit: Exit::FAILED,
            cause: "runner-loss".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
