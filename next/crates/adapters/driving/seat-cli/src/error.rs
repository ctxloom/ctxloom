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
    SeatInUse {
        seat: String,
        since: String,
    },
    /// In use, and a child of an orchestrator.
    SeatInUseByOrchestrator {
        seat: String,
        since: String,
        orchestrator: String,
    },
    NoSuchSeat {
        seat: String,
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
        seat: String,
    },
    IsClosed {
        seat: String,
    },
    /// The seat has children that are not closed; `children` are their names.
    HasOpenChildren {
        seat: String,
        children: String,
    },
    /// A seat of a person's own program is cleared by typing, in its terminal.
    NotClearable {
        seat: String,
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
    AmbiguousSeat {
        given: String,
        matches: String,
    },
    AmbiguousEntry {
        given: String,
        matches: String,
    },
    /// A stop was asked for, and the time for it passed with the seat not stopped.
    StopNotOver {
        seat: String,
    },
    /// The answer was recorded, and the run had declined the ask by then.
    AnswerLate {
        entry: String,
    },
    /// `seat send` was given no text, and none comes on standard input.
    NoText,
    /// `seat transcript` was given no seat.
    NoSeatGiven,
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
    /// A one-off request was ended by a signal that ended this program (Ctrl-C, a closed terminal).
    Interrupted {
        signal: i32,
    },
    /// The agent could not be run on this terminal.
    RunnerFailed {
        seat: String,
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
            Self::NoText | Self::NoRequest | Self::NoSeatGiven | Self::StdinUnreadable { .. }
        )
    }

    /// The exit code of the command that ends in this error: the one table of the program's codes (see `EXIT_CODES`).
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::NoText | Self::NoRequest | Self::NoSeatGiven | Self::StdinUnreadable { .. } => {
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
            Self::SeatInUse { .. } => code!("seat-in-use"),
            Self::SeatInUseByOrchestrator { .. } => code!("seat-in-use-by-orchestrator"),
            Self::NoSuchSeat { .. } => code!("no-such-seat"),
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
            Self::IsClosed { .. } => code!("is-closed"),
            Self::HasOpenChildren { .. } => code!("has-open-children"),
            Self::NotClearable { .. } => code!("not-clearable"),
            Self::TooLarge { .. } => code!("too-large"),
            Self::IdUsed { .. } => code!("id-used"),
            Self::ConfigInvalid { .. } => code!("config-invalid"),
            Self::AmbiguousSeat { .. } => code!("ambiguous-seat"),
            Self::AmbiguousEntry { .. } => code!("ambiguous-entry"),
            Self::StopNotOver { .. } => code!("stop-not-over"),
            Self::AnswerLate { .. } => code!("answer-late"),
            Self::NoText => code!("no-text"),
            Self::NoRequest => code!("no-request"),
            Self::UsageLimit { .. } => code!("usage-limit"),
            Self::AskUnanswered { .. } => code!("ask-unanswered"),
            Self::OneOffFailed { .. } => code!("one-off-failed"),
            Self::Interrupted { .. } => code!("interrupted"),
            Self::NoSeatGiven => code!("no-seat-given"),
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

    fn args(&self) -> Vec<(&str, Arg)> {
        let s = |name, value: &str| -> (&str, Arg) { (name, value.into()) };
        match self {
            Self::NeedsTerminal { command } => vec![s("command", command)],
            Self::SeatInUse { seat, since } => vec![s("seat", seat), s("since", since)],
            Self::SeatInUseByOrchestrator {
                seat,
                since,
                orchestrator,
            } => vec![
                s("seat", seat),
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
            Self::NoSuchSeat { seat }
            | Self::NotRunning { seat }
            | Self::IsClosed { seat }
            | Self::NotClearable { seat }
            | Self::StopNotOver { seat } => {
                vec![s("seat", seat)]
            }
            Self::HasOpenChildren { seat, children } => {
                vec![s("seat", seat), s("children", children)]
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
            Self::AmbiguousSeat { given, matches } | Self::AmbiguousEntry { given, matches } => {
                vec![s("given", given), s("matches", matches)]
            }
            Self::NoText | Self::NoRequest | Self::NoSeatGiven | Self::KeyRefused => Vec::new(),
            Self::UsageLimit { lifts } => vec![s("lifts", lifts)],
            Self::AskUnanswered { ask, tool, input } => {
                vec![s("ask", ask), s("tool", tool), s("input", input)]
            }
            Self::OneOffFailed { why } => vec![s("why", why)],
            Self::Interrupted { signal } => vec![("signal", Arg::Int(i64::from(*signal)))],
            Self::StdinUnreadable { ext_err_txt } => vec![s("ext_err_txt", ext_err_txt)],
            Self::UnknownRefusal { reason } => vec![("reason", Arg::Int(i64::from(*reason)))],
            Self::RunnerFailed { seat, ext_err_txt } => {
                vec![s("seat", seat), s("ext_err_txt", ext_err_txt)]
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
