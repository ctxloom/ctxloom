//! The program's own errors, each with a code and its en-US text in `locales/en-US/messages.ftl`. What other crates fail
//! with is boxed as it is (their own codes and texts, found by [`crate::messages`]).

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// What reaches the person, whoever made it.
pub type Failure = Box<dyn Diagnostic>;

/// A diagnostic of any crate, as a failure.
pub fn boxed(d: impl Diagnostic + 'static) -> Failure {
    Box::new(d)
}

/// What went wrong in the program's own parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NextError {
    /// The working directory, needed for a path that is not absolute, cannot be read.
    WorkingDirectory { ext_err_txt: String },
    /// The program's own place, needed to start it again or to find what lies beside it, is not known.
    ThisProgram { ext_err_txt: String },
    /// The supervisor ended in failure.
    SupervisorFailed { why: String },
    /// A plain stop whose question "how many agents run" fails (the daemon did not serve in time, or it answered with a failure, as
    /// when its bus has not answered): it ends the daemon all the same, and says first that it could not ask, why, and that agents may run.
    DaemonNotAsked { why: String },
    /// As above, for a stop that is to end the agents too: refused, and nothing is stopped.
    AgentsNotStopped { seconds: u64 },
    /// No daemon runs, and a stop was to end the agents too: agents can outlive a daemon, so this is no success.
    NoDaemonToEndAgents,
    /// The stop did not come to an end.
    StopFailed { why: String },
    /// The daemon ended in failure.
    DaemonFailed { why: String },
    /// The supervisor could not be started.
    CannotStartSupervisor {
        program: String,
        ext_err_txt: String,
        log: String,
    },
    /// The supervisor started and ended, in failure, before the daemon served.
    SupervisorEnded { status: String, log: String },
    /// The daemon was not serving when the time given to it was over.
    DaemonNotServing { seconds: u64, log: String },
    /// The system's way to be told of a file could not be had.
    WatchFailed { ext_err_txt: String },
    /// The runner could not do what it is for, and says what it was doing.
    RunnerFailed { why: String },
    /// A run's record cannot be opened, because it is damaged: a lock, a missing right or a full disk is told apart from it. Nothing
    /// starts, and nothing is deleted; the person has the record set aside.
    RunRecordDamaged {
        worker: String,
        file: String,
        problem: String,
    },
    /// An agent of an earlier run of the worker still runs where ctxloom cannot end it: nothing is started beside it, and it is waited
    /// for by its exit.
    OldAgentRuns {
        worker: String,
        place: String,
        why: String,
    },
    /// A record could not be set aside.
    SetAsideFailed { worker: String, why: String },
    /// A record is not set aside while its worker has a runner: what is running holds it.
    SetAsideInUse { worker: String },
    /// The worker has no damaged run record to set aside.
    NothingDamaged { worker: String },
    /// The worker's run was ended because the daemon was replaced by a version that this runner cannot talk to. Said to the person whose
    /// terminal it was; nothing failed.
    RunEndedForUpgrade { worker: String },
    /// The hook could not be run at all.
    HookFailed { why: String },
    /// The hook's input was cut short; what was read was passed on.
    HookInputCut { why: String },
    /// `project trust` was run by an agent of ctxloom's: only the person agrees to a project. `variable` is what showed it.
    TrustByAgent { variable: String },
    /// `project trust` asks the person, so it needs their terminal: both its input and its output.
    TrustNeedsTerminal,
    /// The library of the project cannot be read, so there is nothing to show; `why` names the file and the key.
    ProjectUnreadable { why: String },
    /// What `project trust` shows could not be written to the terminal.
    TrustTerminal { ext_err_txt: String },
    /// `project trust` was run in a folder that is in no project.
    NoProjectHere { folder: String },
    /// The person did not say yes: the project is not trusted, and nothing was changed.
    NotTrusted { project: String },
    /// The test home that the environment names cannot be used. Made only by a build with `test-support`.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    TestHome { path: String, ext_err_txt: String },
}

impl Diagnostic for NextError {
    fn code(&self) -> &str {
        match self {
            Self::WorkingDirectory { .. } => code!("working-directory"),
            Self::ThisProgram { .. } => code!("this-program"),
            Self::SupervisorFailed { .. } => code!("supervisor-failed"),
            Self::DaemonNotAsked { .. } => code!("daemon-not-asked"),
            Self::AgentsNotStopped { .. } => code!("agents-not-stopped"),
            Self::NoDaemonToEndAgents => code!("no-daemon-to-end-agents"),
            Self::StopFailed { .. } => code!("stop-failed"),
            Self::DaemonFailed { .. } => code!("daemon-failed"),
            Self::CannotStartSupervisor { .. } => code!("cannot-start-supervisor"),
            Self::SupervisorEnded { .. } => code!("supervisor-ended"),
            Self::DaemonNotServing { .. } => code!("daemon-not-serving"),
            Self::WatchFailed { .. } => code!("watch-failed"),
            Self::RunnerFailed { .. } => code!("runner-failed"),
            Self::RunRecordDamaged { .. } => code!("run-record-damaged"),
            Self::OldAgentRuns { .. } => code!("old-agent-runs"),
            Self::SetAsideFailed { .. } => code!("set-aside-failed"),
            Self::SetAsideInUse { .. } => code!("set-aside-in-use"),
            Self::NothingDamaged { .. } => code!("nothing-damaged"),
            Self::RunEndedForUpgrade { .. } => code!("run-ended-for-upgrade"),
            Self::HookFailed { .. } => code!("hook-failed"),
            Self::HookInputCut { .. } => code!("hook-input-cut"),
            Self::TrustByAgent { .. } => code!("trust-by-agent"),
            Self::TrustNeedsTerminal => code!("trust-needs-terminal"),
            Self::ProjectUnreadable { .. } => code!("project-unreadable"),
            Self::TrustTerminal { .. } => code!("trust-terminal"),
            Self::NoProjectHere { .. } => code!("no-project-here"),
            Self::NotTrusted { .. } => code!("not-trusted"),
            Self::TestHome { .. } => code!("test-home"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::WorkingDirectory { ext_err_txt }
            | Self::ThisProgram { ext_err_txt }
            | Self::TrustTerminal { ext_err_txt }
            | Self::WatchFailed { ext_err_txt } => {
                vec![("ext_err_txt", ext_err_txt.as_str().into())]
            }
            Self::SupervisorFailed { why }
            | Self::StopFailed { why }
            | Self::DaemonFailed { why }
            | Self::HookFailed { why }
            | Self::ProjectUnreadable { why }
            | Self::RunnerFailed { why }
            | Self::HookInputCut { why } => vec![("why", why.as_str().into())],
            Self::CannotStartSupervisor {
                program,
                ext_err_txt,
                log,
            } => vec![
                ("program", program.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
                ("log", log.as_str().into()),
            ],
            Self::SupervisorEnded { status, log } => vec![
                ("status", status.as_str().into()),
                ("log", log.as_str().into()),
            ],
            Self::DaemonNotServing { seconds, log } => vec![
                ("seconds", Arg::Uint(*seconds)),
                ("log", log.as_str().into()),
            ],
            Self::RunRecordDamaged {
                worker,
                file,
                problem,
            } => vec![
                ("worker", worker.as_str().into()),
                ("file", file.as_str().into()),
                ("problem", problem.as_str().into()),
            ],
            Self::OldAgentRuns { worker, place, why } => vec![
                ("worker", worker.as_str().into()),
                ("place", place.as_str().into()),
                ("why", why.as_str().into()),
            ],
            Self::SetAsideFailed { worker, why } => {
                vec![
                    ("worker", worker.as_str().into()),
                    ("why", why.as_str().into()),
                ]
            }
            Self::SetAsideInUse { worker }
            | Self::NothingDamaged { worker }
            | Self::RunEndedForUpgrade { worker } => {
                vec![("worker", worker.as_str().into())]
            }
            Self::DaemonNotAsked { why } => vec![("why", why.as_str().into())],
            Self::AgentsNotStopped { seconds } => vec![("seconds", Arg::Uint(*seconds))],
            Self::NoDaemonToEndAgents | Self::TrustNeedsTerminal => Vec::new(),
            Self::TrustByAgent { variable } => vec![("variable", variable.as_str().into())],
            Self::NoProjectHere { folder } => vec![("folder", folder.as_str().into())],
            Self::NotTrusted { project } => vec![("project", project.as_str().into())],
            Self::TestHome { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for NextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for NextError {}

/// One value of every error, for the catalog test.
#[cfg(test)]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut samples = crate::change::diagnostic_samples();
    samples.extend(own_samples());
    samples
}

#[cfg(test)]
fn own_samples() -> Vec<Box<dyn Diagnostic>> {
    let some = |s: &str| s.to_string();
    vec![
        Box::new(NextError::WorkingDirectory {
            ext_err_txt: some("gone"),
        }),
        Box::new(NextError::ThisProgram {
            ext_err_txt: some("no /proc"),
        }),
        Box::new(NextError::SupervisorFailed {
            why: some("its lock"),
        }),
        Box::new(NextError::StopFailed {
            why: some("it stayed"),
        }),
        Box::new(NextError::DaemonFailed {
            why: some("the bus"),
        }),
        Box::new(NextError::CannotStartSupervisor {
            program: some("/bin/ctxloom-next"),
            ext_err_txt: some("no such file"),
            log: some("/d/supervisor/supervisor.log"),
        }),
        Box::new(NextError::SupervisorEnded {
            status: some("exit status: 1"),
            log: some("/d/supervisor/supervisor.log"),
        }),
        Box::new(NextError::DaemonNotServing {
            seconds: 30,
            log: some("/d/supervisor/supervisor.log"),
        }),
        Box::new(NextError::WatchFailed {
            ext_err_txt: some("too many watches"),
        }),
        Box::new(NextError::HookFailed {
            why: some("no runtime"),
        }),
        Box::new(NextError::RunnerFailed {
            why: some("the bus: it has not been started"),
        }),
        Box::new(NextError::RunRecordDamaged {
            worker: some("brisk-copper-moth"),
            file: some("/d/workers/brisk-copper-moth/runs/brisk-copper-moth.1.db"),
            problem: some("file is not a database"),
        }),
        Box::new(NextError::OldAgentRuns {
            worker: some("brisk-copper-moth"),
            place: some("process 4242 on this machine"),
            why: some("it runs where ctxloom cannot reach it"),
        }),
        Box::new(NextError::SetAsideFailed {
            worker: some("brisk-copper-moth"),
            why: some("permission denied"),
        }),
        Box::new(NextError::SetAsideInUse {
            worker: some("brisk-copper-moth"),
        }),
        Box::new(NextError::NothingDamaged {
            worker: some("brisk-copper-moth"),
        }),
        Box::new(NextError::RunEndedForUpgrade {
            worker: some("amber-quiet-heron"),
        }),
        Box::new(NextError::DaemonNotAsked {
            why: some("it did not serve within 15 seconds"),
        }),
        Box::new(NextError::AgentsNotStopped { seconds: 15 }),
        Box::new(NextError::NoDaemonToEndAgents),
        Box::new(NextError::HookInputCut {
            why: some("it did not end within 5 s"),
        }),
        Box::new(NextError::TrustByAgent {
            variable: some("CTXLOOM_DOOR"),
        }),
        Box::new(NextError::TrustNeedsTerminal),
        Box::new(NextError::ProjectUnreadable {
            why: some("/work/p/.ctxloom/config.yaml: agents: no such profile"),
        }),
        Box::new(NextError::TrustTerminal {
            ext_err_txt: some("broken pipe"),
        }),
        Box::new(NextError::NoProjectHere {
            folder: some("/work"),
        }),
        Box::new(NextError::NotTrusted {
            project: some("/work/p/.ctxloom"),
        }),
        Box::new(NextError::TestHome {
            path: some("/t"),
            ext_err_txt: some("denied"),
        }),
    ]
}
