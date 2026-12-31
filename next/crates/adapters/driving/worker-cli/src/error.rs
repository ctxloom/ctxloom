use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// Why a command did not do what was asked: a refusal of the daemon, or a failure. Its message says what to do, and its code
/// is the stable word that ends what a refusal says on the error output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliError {
    /// `run` and `resume` need a terminal, and this is none.
    NeedsTerminal {
        command: String,
    },
    WorkerInUse {
        worker: String,
        since: String,
        /// Where it runs: `this machine`.
        place: String,
    },
    /// In use, and a child of an orchestrator.
    WorkerInUseByOrchestrator {
        worker: String,
        since: String,
        orchestrator: String,
    },
    NoSuchWorker {
        worker: String,
    },
    NoSuchRole {
        role: String,
        roles: String,
    },
    /// No role at all is written yet.
    NoRoles {
        role: String,
    },
    NoContainer {
        role: String,
    },
    PromptsOff {
        role: String,
    },
    /// The role's permission mode is not supported on the host yet.
    ModeNotSupported {
        role: String,
        mode: String,
    },
    NoSuchEntry {
        entry: String,
    },
    EntryEnded {
        entry: String,
        since: String,
        how: String,
    },
    WrongKind {
        entry: String,
        kinds: String,
    },
    RoleInvalid {
        role: String,
        file: String,
        key: String,
        allowed: String,
        problem: String,
    },
    /// The answer is no option of the ask.
    NotAnOption {
        entry: String,
        options: String,
    },
    NotRunning {
        worker: String,
    },
    /// The directory of a worker that she resumes is gone: it works in its own, and the start is refused.
    DirectoryGone {
        worker: String,
        directory: String,
    },
    IsClosed {
        worker: String,
    },
    /// The record of a run of the worker cannot be opened, so nothing starts until the person has it set aside.
    RecordDamaged {
        worker: String,
    },
    /// The agent of an earlier run still runs where ctxloom cannot end it: nothing starts beside it.
    OldAgentRuns {
        worker: String,
        place: String,
    },
    /// A stop that came while the worker was being started: it started nothing.
    StoppedBeforeStarted {
        worker: String,
    },
    /// The worker has children that are not closed; `children` are their names.
    HasOpenChildren {
        worker: String,
        children: String,
    },
    /// A worker of a person's own program is cleared by typing, in its terminal.
    NotClearable {
        worker: String,
    },
    /// A text that cannot arrive: what it is, and its size and the limit in bytes.
    TooLarge {
        what: String,
        size: u64,
        limit: u64,
    },
    /// The id was used before, for other words.
    IdUsed {
        id: String,
    },
    /// What is wrong in the settings file.
    ConfigInvalid {
        file: String,
        key: String,
        allowed: String,
        problem: String,
    },
    AmbiguousWorker {
        given: String,
        matches: String,
    },
    AmbiguousEntry {
        given: String,
        matches: String,
    },
    /// A stop was asked for, and the time for it passed with the worker not stopped.
    StopNotOver {
        worker: String,
    },
    /// The answer was recorded, and the run had declined the ask by then.
    AnswerLate {
        entry: String,
    },
    /// `worker send` was given no text, and none comes on standard input.
    NoText,
    /// `worker transcript` was given no worker.
    NoWorkerGiven,
    StdinUnreadable {
        ext_err_txt: String,
    },
    /// The daemon refused for a reason this program does not know: it is newer.
    UnknownRefusal {
        reason: i32,
    },
    /// `run --one-shot` was given no text, or an empty one.
    NoRequest,
    /// A one-off request met the provider's usage limit: `lifts` says when it lifts, or that this is not known.
    UsageLimit {
        lifts: String,
    },
    /// A one-off request's ask was not answered in time: the entry it made (or its call, when the daemon was away), and what it
    /// asked to do.
    AskUnanswered {
        ask: String,
        tool: String,
        input: String,
    },
    /// A one-off request ended without an answer: its agent failed, or ended first.
    OneOffFailed {
        why: String,
    },
    /// The start of a one-off request was refused when it was made, after the session was opened: what the daemon says of why, what
    /// it is about, and what to do.
    StartRefused {
        why: String,
        detail: String,
        advice: String,
    },
    /// A one-off request was ended by a signal that ended this program (Ctrl-C, a closed terminal).
    Interrupted {
        signal: i32,
    },
    /// The agent could not be run on this terminal.
    RunnerFailed {
        worker: String,
        ext_err_txt: String,
    },
    /// The daemon could not be reached, or did not answer, within the tries given.
    DaemonGone {
        attempts: u32,
        ext_err_txt: String,
    },
    /// The daemon refused the key: the daemon's record is not the one of the daemon that serves.
    KeyRefused,
    /// The daemon serves, and its bus has not answered: it cannot tell what it holds in truth.
    NoBus {
        ext_err_txt: String,
    },
    CallFailed {
        status: String,
        ext_err_txt: String,
    },
    EmptyAnswer {
        call: String,
    },
}

impl CliError {
    /// A refusal or failure the daemon is not to be blamed for: the command was written wrongly. Exit code 2.
    pub fn written_wrongly(&self) -> bool {
        matches!(
            self,
            Self::NoText | Self::NoRequest | Self::NoWorkerGiven | Self::StdinUnreadable { .. }
        )
    }

    /// The exit code of the command that ends in this error: the one table of the program's codes (see `EXIT_CODES`).
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::NoText | Self::NoRequest | Self::NoWorkerGiven | Self::StdinUnreadable { .. } => {
                crate::commands::WRITTEN_WRONGLY
            }
            Self::AskUnanswered { .. } => crate::commands::UNANSWERED_ASK,
            Self::UsageLimit { .. } => crate::commands::USAGE_LIMIT,
            Self::Interrupted { signal } => {
                crate::commands::SIGNALLED + u8::try_from(*signal).unwrap_or(0)
            }
            _ => crate::commands::REFUSED,
        }
    }
}

impl Diagnostic for CliError {
    fn code(&self) -> &str {
        use coded_diagnostic::code;
        match self {
            Self::NeedsTerminal { .. } => code!("needs-terminal"),
            Self::WorkerInUse { .. } => code!("worker-in-use"),
            Self::WorkerInUseByOrchestrator { .. } => code!("worker-in-use-by-orchestrator"),
            Self::NoSuchWorker { .. } => code!("no-such-worker"),
            Self::NoSuchRole { .. } => code!("no-such-role"),
            Self::NoRoles { .. } => code!("no-roles"),
            Self::NoContainer { .. } => code!("no-container"),
            Self::PromptsOff { .. } => code!("prompts-off"),
            Self::ModeNotSupported { .. } => code!("mode-not-supported"),
            Self::NoSuchEntry { .. } => code!("no-such-entry"),
            Self::EntryEnded { .. } => code!("entry-ended"),
            Self::WrongKind { .. } => code!("wrong-kind"),
            Self::RoleInvalid { .. } => code!("role-invalid"),
            Self::NotAnOption { .. } => code!("not-an-option"),
            Self::NotRunning { .. } => code!("not-running"),
            Self::DirectoryGone { .. } => code!("directory-gone"),
            Self::IsClosed { .. } => code!("is-closed"),
            Self::HasOpenChildren { .. } => code!("has-open-children"),
            Self::NotClearable { .. } => code!("not-clearable"),
            Self::StoppedBeforeStarted { .. } => code!("stopped-before-started"),
            Self::RecordDamaged { .. } => code!("record-damaged"),
            Self::OldAgentRuns { .. } => code!("old-agent-runs"),
            Self::TooLarge { .. } => code!("too-large"),
            Self::IdUsed { .. } => code!("id-used"),
            Self::ConfigInvalid { .. } => code!("config-invalid"),
            Self::AmbiguousWorker { .. } => code!("ambiguous-worker"),
            Self::AmbiguousEntry { .. } => code!("ambiguous-entry"),
            Self::StopNotOver { .. } => code!("stop-not-over"),
            Self::AnswerLate { .. } => code!("answer-late"),
            Self::NoText => code!("no-text"),
            Self::NoRequest => code!("no-request"),
            Self::UsageLimit { .. } => code!("usage-limit"),
            Self::AskUnanswered { .. } => code!("ask-unanswered"),
            Self::OneOffFailed { .. } => code!("one-off-failed"),
            Self::StartRefused { .. } => code!("start-refused"),
            Self::Interrupted { .. } => code!("interrupted"),
            Self::NoWorkerGiven => code!("no-worker-given"),
            Self::StdinUnreadable { .. } => code!("stdin-unreadable"),
            Self::UnknownRefusal { .. } => code!("unknown-refusal"),
            Self::RunnerFailed { .. } => code!("runner-failed"),
            Self::DaemonGone { .. } => code!("daemon-gone"),
            Self::KeyRefused => code!("key-refused"),
            Self::NoBus { .. } => code!("no-bus"),
            Self::CallFailed { .. } => code!("call-failed"),
            Self::EmptyAnswer { .. } => code!("empty-answer"),
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm for each error: the list is the catalog's"
    )]
    fn args(&self) -> Vec<(&str, Arg)> {
        let s = |name, value: &str| -> (&str, Arg) { (name, value.into()) };
        match self {
            Self::NeedsTerminal { command } => vec![s("command", command)],
            Self::WorkerInUse {
                worker,
                since,
                place,
            } => vec![s("worker", worker), s("since", since), s("place", place)],
            Self::WorkerInUseByOrchestrator {
                worker,
                since,
                orchestrator,
            } => vec![
                s("worker", worker),
                s("since", since),
                s("orchestrator", orchestrator),
            ],
            Self::ConfigInvalid {
                file,
                key,
                allowed,
                problem,
            } => vec![
                s("file", file),
                s("key", key),
                s("allowed", allowed),
                s("problem", problem),
            ],
            Self::IdUsed { id } => vec![s("id", id)],
            Self::NoSuchWorker { worker }
            | Self::NotRunning { worker }
            | Self::IsClosed { worker }
            | Self::StoppedBeforeStarted { worker }
            | Self::RecordDamaged { worker }
            | Self::NotClearable { worker }
            | Self::StopNotOver { worker } => {
                vec![s("worker", worker)]
            }
            Self::OldAgentRuns { worker, place } => vec![s("worker", worker), s("place", place)],
            Self::DirectoryGone { worker, directory } => {
                vec![s("worker", worker), s("directory", directory)]
            }
            Self::HasOpenChildren { worker, children } => {
                vec![s("worker", worker), s("children", children)]
            }
            Self::TooLarge { what, size, limit } => vec![
                s("what", what),
                ("size", Arg::Uint(*size)),
                ("limit", Arg::Uint(*limit)),
            ],
            Self::NoSuchRole { role, roles } => vec![s("role", role), s("roles", roles)],
            Self::NoContainer { role } | Self::PromptsOff { role } | Self::NoRoles { role } => {
                vec![s("role", role)]
            }
            Self::ModeNotSupported { role, mode } => vec![s("role", role), s("mode", mode)],
            Self::NoSuchEntry { entry } | Self::AnswerLate { entry } => vec![s("entry", entry)],
            Self::EntryEnded { entry, since, how } => {
                vec![s("entry", entry), s("since", since), s("how", how)]
            }
            Self::WrongKind { entry, kinds } => vec![s("entry", entry), s("kinds", kinds)],
            Self::NotAnOption { entry, options } => vec![s("entry", entry), s("options", options)],
            Self::RoleInvalid {
                role,
                file,
                key,
                allowed,
                problem,
            } => vec![
                s("role", role),
                s("file", file),
                s("key", key),
                s("allowed", allowed),
                s("problem", problem),
            ],
            Self::AmbiguousWorker { given, matches } | Self::AmbiguousEntry { given, matches } => {
                vec![s("given", given), s("matches", matches)]
            }
            Self::NoText | Self::NoRequest | Self::NoWorkerGiven | Self::KeyRefused => Vec::new(),
            Self::UsageLimit { lifts } => vec![s("lifts", lifts)],
            Self::AskUnanswered { ask, tool, input } => {
                vec![s("ask", ask), s("tool", tool), s("input", input)]
            }
            Self::OneOffFailed { why } => vec![s("why", why)],
            Self::StartRefused {
                why,
                detail,
                advice,
            } => vec![s("why", why), s("detail", detail), s("advice", advice)],
            Self::Interrupted { signal } => vec![("signal", Arg::Int(i64::from(*signal)))],
            Self::StdinUnreadable { ext_err_txt } => vec![s("ext_err_txt", ext_err_txt)],
            Self::UnknownRefusal { reason } => vec![("reason", Arg::Int(i64::from(*reason)))],
            Self::RunnerFailed {
                worker,
                ext_err_txt,
            } => {
                vec![s("worker", worker), s("ext_err_txt", ext_err_txt)]
            }
            Self::DaemonGone {
                attempts,
                ext_err_txt,
            } => vec![
                ("attempts", Arg::Uint(u64::from(*attempts))),
                s("ext_err_txt", ext_err_txt),
            ],
            Self::NoBus { ext_err_txt } => vec![s("ext_err_txt", ext_err_txt)],
            Self::CallFailed {
                status,
                ext_err_txt,
            } => vec![s("status", status), s("ext_err_txt", ext_err_txt)],
            Self::EmptyAnswer { call } => vec![s("call", call)],
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for CliError {}
