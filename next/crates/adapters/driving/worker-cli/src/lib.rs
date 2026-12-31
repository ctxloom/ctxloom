//! The person's commands: `run ROLE`, `worker list|show|resume|send|stop|close|transcript`, `inbox list|show|answer|resend|dismiss`,
//! `config show`, and the daemon's side of `daemon stop`. A client of the person's door: it sees the wire types and nothing of
//! the daemon.
//!
//! What they print, their exit codes and their refusals are the proposal's (`.plan/lid/commands.proposal.md`); every form is
//! `[inferred]`. A refusal ends with its stable code in brackets, the code of this crate's error.
//!
//! `run` and `resume` stop at a seam: they get the order from the daemon and give it to a [`Runner`], whose code is not
//! here yet.

mod commands;
mod desk;
mod error;
mod names;
mod one_off;
pub mod plain;
mod render;
#[cfg(test)]
mod script;

pub use commands::{
    config, daemon_stop, inbox, refusal, run, watch, watch_on, worker, ConfigCommand, Context,
    Following, Format, InboxCommand, OneOffEnd, OneOffHow, OneOffOrder, Outcome, OwnEnd, OwnOrder,
    RunArgs, Runner, StartRefusal, Stdin, TranscriptCommand, WayArg, WorkerCommand, EXIT_CODES,
    REFUSED, UNANSWERED_ASK, USAGE_LIMIT, WRITTEN_WRONGLY,
};
pub use desk::{new_call_id, Desk, GrpcDesk, Patience, SessionDesk};
pub use door_proto::person::v1::TerminalOrder;
pub use error::CliError;
pub use names::{resolve, Resolved};
pub use plain::{block, line};
pub use render::{pretty, table, FixedZone, Zone};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::too_many_lines,
    reason = "one value of each error of the crate, listed"
)]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let s = |text: &str| text.to_owned();
    vec![
        Box::new(CliError::NeedsTerminal { command: s("run") }),
        Box::new(CliError::WorkerInUse {
            worker: s("brisk-copper-moth"),
            since: s("17:02"),
            place: s("this machine"),
        }),
        Box::new(CliError::WorkerInUseByOrchestrator {
            worker: s("brisk-copper-moth"),
            since: s("17:02"),
            orchestrator: s("amber-quiet-heron"),
        }),
        Box::new(CliError::NoSuchWorker {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::NoSuchRole {
            role: s("plan"),
            roles: s("developer, planner"),
        }),
        Box::new(CliError::NoRoles { role: s("plan") }),
        Box::new(CliError::NoContainer { role: s("sandbox") }),
        Box::new(CliError::PromptsOff { role: s("free") }),
        Box::new(CliError::ModeNotSupported {
            role: s("free"),
            mode: s("dontAsk"),
        }),
        Box::new(CliError::NoSuchEntry {
            entry: s("calm-amber-otter"),
        }),
        Box::new(CliError::EntryEnded {
            entry: s("calm-amber-otter"),
            since: s("18:47"),
            how: s("declined"),
        }),
        Box::new(CliError::WrongKind {
            entry: s("calm-amber-otter"),
            kinds: s("may be lost"),
        }),
        Box::new(CliError::RoleInvalid {
            role: s("dev"),
            file: s("/d/.ctxloom/config.yaml"),
            key: s("place"),
            allowed: s("host, container"),
            problem: s("worker-config-bad-value"),
        }),
        Box::new(CliError::NotRunning {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::DirectoryGone {
            worker: s("brisk-copper-moth"),
            directory: s("/work/own"),
        }),
        Box::new(CliError::IsClosed {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::HasOpenChildren {
            worker: s("amber-quiet-heron"),
            children: s("brisk-copper-moth, quiet-silver-fern"),
        }),
        Box::new(CliError::OldAgentRuns {
            worker: s("brisk-copper-moth"),
            place: s("process 4242 on this machine"),
        }),
        Box::new(CliError::RecordDamaged {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::StoppedBeforeStarted {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::NotClearable {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::TooLarge {
            what: s("message"),
            size: 600_000,
            limit: 524_288,
        }),
        Box::new(CliError::IdUsed { id: s("m1") }),
        Box::new(CliError::ConfigInvalid {
            file: s("/d/config.json"),
            key: s("ask.wait"),
            allowed: s("a time such as 5m"),
            problem: s("worker-config-bad-value"),
        }),
        Box::new(CliError::AmbiguousWorker {
            given: s("b"),
            matches: s("brisk-copper-moth, bold-otter"),
        }),
        Box::new(CliError::AmbiguousEntry {
            given: s("c"),
            matches: s("calm-amber-otter, calm-red-fox"),
        }),
        Box::new(CliError::StopNotOver {
            worker: s("brisk-copper-moth"),
        }),
        Box::new(CliError::NotAnOption {
            entry: s("calm-amber-otter"),
            options: s("allow-once, deny"),
        }),
        Box::new(CliError::AnswerLate {
            entry: s("calm-amber-otter"),
        }),
        Box::new(CliError::NoText),
        Box::new(CliError::NoRequest),
        Box::new(CliError::UsageLimit {
            lifts: s("it lifts at 18:42"),
        }),
        Box::new(CliError::AskUnanswered {
            ask: s("calm-amber-otter"),
            tool: s("Bash"),
            input: s("touch hi.txt"),
        }),
        Box::new(CliError::OneOffFailed {
            why: s("its agent ended with code 1"),
        }),
        Box::new(CliError::StartRefused {
            why: s("servers-differ"),
            detail: s(" (search)"),
            advice: s("ask again"),
        }),
        Box::new(CliError::Interrupted { signal: 2 }),
        Box::new(CliError::NoWorkerGiven),
        Box::new(CliError::StdinUnreadable {
            ext_err_txt: s("broken pipe"),
        }),
        Box::new(CliError::UnknownRefusal { reason: 99 }),
        Box::new(CliError::RunnerFailed {
            worker: s("brisk-copper-moth"),
            ext_err_txt: s("no terminal"),
        }),
        Box::new(CliError::DaemonGone {
            attempts: 4,
            ext_err_txt: s("connection refused"),
        }),
        Box::new(CliError::KeyRefused),
        Box::new(CliError::NoBus {
            ext_err_txt: s("the daemon has no bus yet"),
        }),
        Box::new(CliError::CallFailed {
            status: s("Internal"),
            ext_err_txt: s("boom"),
        }),
        Box::new(CliError::EmptyAnswer { call: s("c-1") }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
