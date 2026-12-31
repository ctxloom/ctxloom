//! The person's commands, over a [`Desk`]. Each returns an [`Outcome`]: what it prints, on which stream, and its exit code
//! (0 done, also for "nothing to do"; 1 refused or failed, with the reason and what to do on the error output; 2 written
//! wrongly). The command that needs the daemon is given one that serves: the program starts it first.

use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use clap::{Args, Subcommand, ValueEnum};
use coded_diagnostic::Diagnostic;
use door_proto::agent::v1::Way;
use door_proto::person::v1 as wire;
use door_proto::workerdoor::v1 as workers;

use crate::desk::Desk;
use crate::error::CliError;
use crate::names::{resolve, Resolved};
use crate::plain;
use crate::render::{self, Zone};

/// The code of a refusal or a failure.
pub const REFUSED: u8 = 1;
/// The code of a command that was written wrongly.
pub const WRITTEN_WRONGLY: u8 = 2;
/// The code of a one-off request whose ask nobody answered in time.
pub const UNANSWERED_ASK: u8 = 3;
/// The code of a one-off request that met the provider's usage limit.
pub const USAGE_LIMIT: u8 = 4;
/// What a signal adds to its number for the code of the program it ended, as a shell tells it: Ctrl-C is 130, a closed
/// terminal 129, a terminate 143. [inferred]
pub const SIGNALLED: u8 = 128;

/// Where a worker that is in use runs, when the daemon says no more: the old core's workers all run here.
const THIS_MACHINE: &str = "this machine";

/// The one table of the program's exit codes, as the help of `run` prints it. No number is used twice: the codes from 128 are a
/// signal's, and the program of a terminal worker ends with its agent's own code, which is the agent's and not the program's.
pub const EXIT_CODES: &str = "Exit codes:
  0    done, also for \"nothing to do\"; for --one-shot, the request was answered
  1    refused or failed, with the reason and what to do on standard error
  2    the command was written wrongly
  3    --one-shot: an ask was not answered in time; the request ended, and the ask is named
  4    --one-shot: the provider's usage limit is reached; nothing waits for it, and the output says when it lifts
  128+N  ended by signal N: --one-shot (Ctrl-C 130, a closed terminal 129, a terminate 143); a worker at your terminal that was stopped
         by a terminate (143), by a killed program (128 and its signal), or by the closing of the terminal (129, nothing is printed)
  Otherwise a worker at your terminal ends with the exit code of its program.";

/// What a command did: its output, on the streams, and its exit code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    fn done(stdout: String) -> Self {
        Self {
            code: 0,
            stdout,
            stderr: String::new(),
        }
    }

    /// A refusal: the reason and what to do, ending in the stable code.
    pub fn refused(error: &CliError) -> Self {
        Self {
            code: error.exit_code(),
            stdout: String::new(),
            stderr: format!("{} ({})\n", plain::line(&say(error)), error.code()),
        }
    }
}

/// The error in words, from this crate's own catalog.
fn say(error: &CliError) -> String {
    struct Words<'a>(&'a CliError);
    impl std::fmt::Display for Words<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            coded_diagnostic::catalog::render(crate::EN_US.1, self.0, f)
        }
    }
    Words(error).to_string()
}

/// The agent's own program on the person's terminal: the runner's code, which this crate does not hold. The command gets its
/// order from the daemon and ends here.
pub trait Runner: Send + Sync {
    /// Runs the agent on this terminal until it ends; the answer is the program's exit code.
    fn run(&self, order: wire::TerminalOrder) -> Result<i32, CliError>;

    /// Runs the agent of a worker of hers on this terminal, on the new core, until it ends: how it ended. This process is the run's runner.
    fn run_own(&self, order: OwnOrder) -> Result<OwnEnd, CliError> {
        Err(CliError::RunnerFailed {
            worker: order.worker,
            ext_err_txt: "this runner has no workers of the new core".to_owned(),
        })
    }

    /// Says `text` on the person's terminal now, before the agent takes it over, and whether it did: a runner that does not leaves the
    /// text to the command's own output, which is shown when the agent has ended.
    fn say(&self, _text: &str) -> bool {
        false
    }

    /// Runs the agent of a one-off request, in this process, until its first turn ends or something ends it first: how it ended,
    /// and what it answered. `refused` comes if the daemon says that the start was refused after the session was opened: no run is then
    /// to be waited for. [inferred] A runner that cannot says so.
    fn run_one_off(
        &self,
        order: OneOffOrder,
        refused: futures::future::BoxFuture<'_, StartRefusal>,
    ) -> Result<OneOffEnd, CliError> {
        drop(refused);
        Err(CliError::RunnerFailed {
            worker: order.session,
            ext_err_txt: "this runner has no one-off requests".to_owned(),
        })
    }
}

/// The run of a worker of hers that the daemon made, for the process that is its runner at her terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnOrder {
    pub worker: String,
    pub session: String,
    pub run: String,
    /// The record of the run's door, which holds the key and the daemon's address.
    pub record: PathBuf,
    /// The directory the command ran in (the worker works in its own).
    pub directory: PathBuf,
    /// What the person has been told already of what the role brings that is not given.
    pub noted: Vec<String>,
}

/// How the program of her worker came to its end, as her command tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnEnd {
    /// The exit code of the command: the program's own; 128 and the signal if it was stopped.
    pub code: u8,
    /// One line of why it ended and how to resume, when it was not her own closing of the terminal; empty otherwise.
    pub said: String,
}

/// The session of a one-off request that the daemon opened, for the process that is its runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneOffOrder {
    pub session: String,
    pub run: String,
    /// The record of the run's door, which holds the key and the daemon's address.
    pub record: PathBuf,
    pub directory: PathBuf,
    /// What the person has been told already of what the role brings that is not given: the runner says the rest of what the start
    /// says, which only the start knows (what the companions could not bring).
    pub noted: Vec<String>,
}

/// A start that was refused: why, what it is about, and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartRefusal {
    pub why: String,
    pub detail: String,
    pub advice: String,
}

/// How a one-off request ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OneOffHow {
    /// Its first turn was answered.
    Answered,
    /// Its agent failed, or ended, without an answer.
    Failed { why: String },
    /// The provider's usage limit; `lifts_at` is when it lifts, when the provider said.
    UsageLimit { lifts_at: Option<SystemTime> },
    /// The ask `call` was not answered in time: what the agent asked to run, as it asked.
    UnansweredAsk {
        call: String,
        tool: String,
        input: String,
    },
    /// Ended by a signal that this process got.
    Signalled { signal: i32 },
    /// The start was refused, and no run began.
    Refused(StartRefusal),
}

/// A one-off request's end, as its runner knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneOffEnd {
    pub run: String,
    pub how: OneOffHow,
    /// What the agent answered in its turn; empty if it did not.
    pub answer: String,
}

/// Standard input, as a command reads it.
pub trait Stdin: Send + Sync {
    fn is_terminal(&self) -> bool;
    fn read_all(&self) -> io::Result<String>;
}

/// Everything a command is given besides its arguments.
pub struct Context<'a> {
    pub desk: &'a dyn Desk,
    pub sessions: &'a dyn crate::desk::SessionDesk,
    pub runner: &'a dyn Runner,
    pub stdin: &'a dyn Stdin,
    pub now: SystemTime,
    /// The machine's time zone, which the program read once.
    pub zone: &'a dyn Zone,
    pub json: bool,
    /// Whether standard input and output are a terminal: the one thing `run` and `resume` need.
    pub terminal: bool,
    /// The folder the command ran in.
    pub directory: PathBuf,
    /// Makes the id of a call: made once for a command, and kept while it repeats.
    pub new_id: &'a (dyn Fn() -> String + Send + Sync),
}

// --- the arguments -------------------------------------------------------------------------------------------------------------

/// The output format, as today's ctxloom has it: `--format text|json`; without it json when stdout is not a terminal, else text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

impl Format {
    /// What was asked for, else json when standard output is no terminal, else text.
    pub fn choose(asked: Option<Format>, stdout_is_terminal: bool) -> Format {
        asked.unwrap_or(if stdout_is_terminal {
            Format::Text
        } else {
            Format::Json
        })
    }
}

#[derive(Args, Debug, Clone)]
#[command(after_help = EXIT_CODES)]
pub struct RunArgs {
    /// The role of the worker. The first word is the role, and no longer the prompt. With --one-shot it may be left out: the
    /// role is then `default`.
    #[arg(required_unless_present = "one_shot")]
    pub role: Option<String>,
    /// What the worker is called in lists.
    #[arg(long, conflicts_with = "one_shot")]
    pub title: Option<String>,
    /// Runs the role once on this request, with no worker: only the run is recorded. The answer is printed alone on standard output
    /// (with --format json, an object with the answer, how it ended and the exit code), everything else on standard error. `-`
    /// reads the request from standard input. It does not wait for a usage limit to lift, and ends when an ask is not answered.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    pub one_shot: Option<String>,
    /// Starts the worker without what its profiles cannot give (a fragment, a bundle or a parent that is not there), and says what it
    /// went without; otherwise a profile that cannot be put together as it is written refuses the start.
    #[arg(long)]
    pub degraded: bool,
}

/// The role of a one-off request that names none (decided by the Captain, 27 December): a project without it is refused, and the refusal lists the roles.
pub const ONE_OFF_ROLE: &str = "default";

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum WayArg {
    Wake,
    Steer,
    Urgent,
    Interrupt,
}

impl From<WayArg> for Way {
    fn from(way: WayArg) -> Self {
        match way {
            WayArg::Wake => Way::Wake,
            WayArg::Steer => Way::Steer,
            WayArg::Urgent => Way::Urgent,
            WayArg::Interrupt => Way::Interrupt,
        }
    }
}

#[derive(Subcommand, Debug, Clone)]
pub enum WorkerCommand {
    /// The workers, with their states.
    List,
    /// One worker: where it works, what it runs, and its runs.
    Show { name: String },
    /// Brings a stopped or ended worker back, in its conversation, on this terminal.
    Resume { name: String },
    /// Sends a message to a worker. The text is the last word, or standard input.
    Send {
        name: String,
        /// How it is delivered: `wake` waits for the end of a turn, `interrupt` cuts it.
        way: WayArg,
        text: Option<String>,
        /// The message's own id. Sent again under it, a message is sent once.
        #[arg(long)]
        id: Option<String>,
    },
    /// Stops a worker, and its agent with everything it started.
    Stop { name: String },
    /// Clears the conversation of a worker: its turn that runs is let end, and its next conversation begins empty, with the guidance as it is then. A worker at a terminal has its program ended, and the next resume starts empty.
    Clear { name: String },
    /// Sets the title of a worker's present conversation, which stays until its next clear. Without a TEXT, asks the model for a new one.
    Retitle { name: String, text: Option<String> },
    /// Ends a worker for good. Its worktree goes if all in it is committed and no small ignored file is in it. A worker with open children
    /// is refused, and they are named; `--with-children` closes them first, the deepest first.
    Close {
        name: String,
        /// Close the children of the worker first, and theirs before them.
        #[arg(long)]
        with_children: bool,
    },
    /// What a worker did: `transcript NAME` and `transcript show NAME` print its finished turns, each with the messages it answered;
    /// `transcript watch NAME` follows it while it works.
    #[command(args_conflicts_with_subcommands = true)]
    Transcript {
        name: Option<String>,
        #[command(subcommand)]
        how: Option<TranscriptCommand>,
    },
}

#[derive(Subcommand, Debug, Clone)]
pub enum TranscriptCommand {
    /// The finished turns of a worker, each with the messages it answered.
    Show { name: String },
    /// Follows a worker: what its agent writes, as it comes, from the start of the turn that runs, until the worker is closed or you end it
    /// with Ctrl-C, which ends only the watch.
    Watch { name: String },
}

#[derive(Subcommand, Debug, Clone)]
pub enum InboxCommand {
    /// What is open, oldest first; with `--all` also what has ended, each with how.
    List {
        #[arg(long)]
        all: bool,
    },
    /// Everything about one entry.
    Show { name: String },
    /// Answers an entry with one of its options, or with a text.
    Answer { name: String, answer: String },
    /// Sends a message that may be lost again.
    Resend { name: String },
    /// Puts an entry away.
    Dismiss { name: String },
}

#[derive(Subcommand, Debug, Clone)]
pub enum ConfigCommand {
    /// The settings in force, each with its value and where it comes from.
    Show,
}

// --- the daemon's answers ---------------------------------------------------------------------------------------------------------

/// How an entry ended, in the words that the message of a refusal says it with. [inferred] The catalog's messages hold variables
/// and nothing else, so the words of each way are chosen here.
fn ended_words(how: &str) -> String {
    match how {
        "declined" => "declined because nobody had answered in time",
        "closed" => "closed with its turn",
        "answered" => "answered",
        "resent" => "sent again",
        "dismissed" => "dismissed",
        "resumed" => "the child was resumed",
        other => other,
    }
    .to_owned()
}

fn time(stamp: Option<&prost_types::Timestamp>, zone: &dyn Zone) -> String {
    stamp.map(|t| render::clock(t, zone)).unwrap_or_default()
}

fn kinds(list: &[i32]) -> String {
    let words: Vec<&str> = list.iter().map(|k| render::kind_words(*k)).collect();
    words.join(", ")
}

/// A refusal of the daemon as the error that says it.
pub fn refusal(refused: wire::Refused, zone: &dyn Zone) -> CliError {
    use wire::Reason as R;
    match R::try_from(refused.reason).unwrap_or(R::Unspecified) {
        R::Unspecified => CliError::UnknownRefusal {
            reason: refused.reason,
        },
        R::WorkerInUse if refused.orchestrator.is_empty() => CliError::WorkerInUse {
            worker: refused.worker,
            since: time(refused.since.as_ref(), zone),
            place: THIS_MACHINE.to_owned(),
        },
        R::WorkerInUse => CliError::WorkerInUseByOrchestrator {
            worker: refused.worker,
            since: time(refused.since.as_ref(), zone),
            orchestrator: refused.orchestrator,
        },
        R::NoSuchWorker => CliError::NoSuchWorker {
            worker: refused.worker,
        },
        R::NoSuchRole if refused.roles.is_empty() => CliError::NoRoles { role: refused.role },
        R::NoSuchRole => CliError::NoSuchRole {
            role: refused.role,
            roles: refused.roles.join(", "),
        },
        R::NoContainer => CliError::NoContainer { role: refused.role },
        R::PromptsOff => CliError::PromptsOff { role: refused.role },
        R::ModeNotSupported => CliError::ModeNotSupported {
            role: refused.role,
            mode: refused.key,
        },
        R::NoSuchEntry => CliError::NoSuchEntry {
            entry: refused.entry,
        },
        R::EntryEnded => CliError::EntryEnded {
            entry: refused.entry,
            since: time(refused.since.as_ref(), zone),
            how: ended_words(&refused.how),
        },
        R::WrongKind => CliError::WrongKind {
            entry: refused.entry,
            kinds: kinds(&refused.kinds),
        },
        R::RoleInvalid => CliError::RoleInvalid {
            role: refused.role,
            file: refused.file,
            key: refused.key,
            allowed: refused.allowed.join(", "),
            problem: refused.problem,
        },
        R::NotAnOption => CliError::NotAnOption {
            entry: refused.entry,
            options: refused.allowed.join(", "),
        },
        R::NotRunning => CliError::NotRunning {
            worker: refused.worker,
        },
        R::IsClosed => CliError::IsClosed {
            worker: refused.worker,
        },
        R::HasOpenChildren => CliError::HasOpenChildren {
            worker: refused.worker,
            children: refused.children.join(", "),
        },
        R::NotClearable => CliError::NotClearable {
            worker: refused.worker,
        },
        R::TooLarge => CliError::TooLarge {
            what: refused.what,
            size: refused.size,
            limit: refused.limit,
        },
        R::IdUsed => CliError::IdUsed { id: refused.id },
        R::ConfigInvalid => CliError::ConfigInvalid {
            file: refused.file,
            key: refused.key,
            allowed: refused.allowed.join(", "),
            problem: refused.problem,
        },
    }
}

/// An answer that is `oneof { done, refused }`, as a result.
macro_rules! unwrap_answer {
    ($zone:expr, $answer:expr, $module:ident, $yes:ident) => {
        match $answer.answer {
            Some(wire::$module::Answer::$yes(done)) => Ok(done),
            Some(wire::$module::Answer::Refused(refused)) => Err(refusal(refused, $zone)),
            None => Err(CliError::EmptyAnswer {
                call: stringify!($module).to_owned(),
            }),
        }
    };
}

fn finished(result: Result<Outcome, CliError>) -> Outcome {
    result.unwrap_or_else(|e| Outcome::refused(&e))
}

// --- naming ---------------------------------------------------------------------------------------------------------------------

/// The workers of the new core, as the list shows them; none when the daemon has no door for them.
async fn new_lines(ctx: &Context<'_>) -> Result<Vec<workers::WorkerLine>, CliError> {
    match ctx.sessions.door_list(workers::ListWorkersRequest {}).await {
        Ok(listed) => Ok(listed.workers),
        Err(CliError::EmptyAnswer { .. }) => Ok(Vec::new()),
        Err(other) => Err(other),
    }
}

/// How the list says a state of the new core's, in the words of the old.
fn state_of_line(line: &workers::WorkerLine) -> wire::State {
    let kind = match line.state.as_str() {
        "starting" => wire::StateKind::StateStarting,
        "working" => wire::StateKind::StateWorking,
        "idle" => wire::StateKind::StateIdle,
        "given-up" => wire::StateKind::StateGivenUp,
        "damaged" => wire::StateKind::StateDamaged,
        "closing" => wire::StateKind::StateClosing,
        "unreadable" => wire::StateKind::StateUnreadable,
        _ => wire::StateKind::StateStopped,
    };
    wire::State {
        kind: kind as i32,
        since: (line.since > 0).then_some(prost_types::Timestamp {
            seconds: line.since,
            nanos: 0,
        }),
        ..wire::State::default()
    }
}

fn row_of_line(line: &workers::WorkerLine) -> wire::WorkerRow {
    wire::WorkerRow {
        name: line.name.clone(),
        role: line.role.clone(),
        state: Some(state_of_line(line)),
        orchestrator: line.spawner.clone(),
        title: line.title.clone(),
    }
}

/// The worker that a name's beginning is, among the workers there are: a name that begins none goes on as written, and the daemon
/// says there is no such worker.
async fn worker_named(ctx: &Context<'_>, given: &str) -> Result<String, CliError> {
    worker_row(ctx, given).await.map(|(name, _)| name)
}

/// The worker that `given` names, and how the list shows its state, when it shows it: the workers of both cores are among those.
async fn worker_row(
    ctx: &Context<'_>,
    given: &str,
) -> Result<(String, Option<wire::StateKind>), CliError> {
    let listed = ctx.desk.list_workers(wire::ListWorkersRequest {}).await?;
    let mut rows = listed.workers;
    rows.extend(new_lines(ctx).await?.iter().map(row_of_line));
    match resolve(rows.iter().map(|s| s.name.as_str()), given) {
        Resolved::One(name) => {
            let state = rows
                .iter()
                .find(|s| s.name == name)
                .and_then(|s| s.state.as_ref())
                .and_then(|s| wire::StateKind::try_from(s.kind).ok());
            Ok((name, state))
        }
        Resolved::None => Ok((given.to_owned(), None)),
        Resolved::Many(matches) => Err(CliError::AmbiguousWorker {
            given: given.to_owned(),
            matches: matches.join(", "),
        }),
    }
}

/// One worker of the new core with its runs, as the old show has them (newest first).
async fn show_new(
    ctx: &Context<'_>,
    worker: &str,
) -> Result<wire::show_worker_answer::Shown, CliError> {
    use door_proto::workerdoor::v1::show_worker_answer::Answer;
    let answer = ctx
        .sessions
        .door_show(workers::NamedRequest {
            call_id: String::new(),
            worker: worker.to_owned(),
        })
        .await?;
    let shown = match answer.answer {
        Some(Answer::Shown(shown)) => shown,
        Some(Answer::Refused(refused)) => return Err(worker_refusal(refused, "", ctx.zone)),
        None => {
            return Err(CliError::EmptyAnswer {
                call: "show_worker_answer".to_owned(),
            })
        }
    };
    let stamp = |seconds: i64| prost_types::Timestamp { seconds, nanos: 0 };
    let mut runs: Vec<wire::RunLine> = shown
        .runs
        .iter()
        .map(|r| {
            use wire::EndKind as K;
            let kind = match r.how.as_str() {
                "working" => K::EndRunning,
                "exited" => K::EndExited,
                "killed" => K::EndCrashedSignal,
                "stopped" => K::EndStoppedBy,
                "could-not-start" => K::EndCouldNotStart,
                "limit" => K::EndUsageLimit,
                "cleared" => K::EndCleared,
                "upgrade" => K::EndUpgrade,
                _ => K::EndRunnerLost,
            };
            wire::RunLine {
                number: r.number,
                since: Some(stamp(r.since)),
                until: (r.until > 0).then(|| stamp(r.until)),
                end: Some(wire::End {
                    kind: kind as i32,
                    code: r.code,
                    signal: r.signal,
                    ..wire::End::default()
                }),
            }
        })
        .collect();
    runs.reverse();
    Ok(wire::show_worker_answer::Shown {
        row: shown.line.as_ref().map(row_of_line),
        folder: shown.folder,
        runs,
        children: shown.children,
        ..Default::default()
    })
}

/// Whether `worker` is one of the new core's.
async fn is_new(ctx: &Context<'_>, worker: &str) -> Result<bool, CliError> {
    Ok(new_lines(ctx).await?.iter().any(|l| l.name == worker))
}

/// The answer of the workers' door, or its refusal as the error that says it.
fn door_done(ctx: &Context<'_>, answer: workers::WorkerAnswer) -> Result<workers::Done, CliError> {
    match answer.answer {
        Some(workers::worker_answer::Answer::Done(done)) => Ok(done),
        Some(workers::worker_answer::Answer::Refused(refused)) => {
            Err(worker_refusal(refused, "", ctx.zone))
        }
        None | Some(workers::worker_answer::Answer::Said(_)) => Err(CliError::EmptyAnswer {
            call: "worker_answer".to_owned(),
        }),
    }
}

async fn entry_named(ctx: &Context<'_>, given: &str) -> Result<String, CliError> {
    let listed = ctx
        .desk
        .list_inbox(wire::ListInboxRequest { ended: false })
        .await?;
    match resolve(listed.entries.iter().map(|e| e.name.as_str()), given) {
        Resolved::One(name) => Ok(name),
        Resolved::None => Ok(given.to_owned()),
        Resolved::Many(matches) => Err(CliError::AmbiguousEntry {
            given: given.to_owned(),
            matches: matches.join(", "),
        }),
    }
}

// --- run and resume -------------------------------------------------------------------------------------------------------------

/// `ctxloom run ROLE [--title T]`: opens a worker for this terminal and hands over to the runner.
pub async fn run(ctx: &Context<'_>, args: RunArgs) -> Outcome {
    finished(run_inner(ctx, args).await)
}

async fn run_inner(ctx: &Context<'_>, args: RunArgs) -> Result<Outcome, CliError> {
    if let Some(text) = args.one_shot {
        let role = args.role.unwrap_or_else(|| ONE_OFF_ROLE.to_owned());
        return crate::one_off::run(ctx, role, text).await;
    }
    needs_terminal(ctx, "run")?;
    let role = args.role.unwrap_or_default();
    // A worker of hers of this role that runs is not the one that this opens: another is, and she is told, in case she meant it.
    let beside = running_beside(ctx, &role).await;
    let answer = ctx
        .sessions
        .door_run(workers::RunWorkerRequest {
            call_id: (ctx.new_id)(),
            role: role.clone(),
            title: args.title.unwrap_or_default(),
            directory: ctx.directory.display().to_string(),
            may_miss: args.degraded,
        })
        .await?;
    own_start(ctx, answer, &role, beside)
}

/// A worker of hers, of `role`, that runs now: the list of the new core says it. A list that cannot be had says nothing.
async fn running_beside(ctx: &Context<'_>, role: &str) -> Option<String> {
    new_lines(ctx)
        .await
        .ok()?
        .into_iter()
        .find(|l| {
            l.role == role
                && l.spawner.is_empty()
                && matches!(l.state.as_str(), "starting" | "working" | "idle")
        })
        .map(|l| l.name)
}

/// What the door answers to a start of a worker of hers: her command is the run's runner, or the start was refused.
fn own_start(
    ctx: &Context<'_>,
    answer: workers::WorkerAnswer,
    role: &str,
    beside: Option<String>,
) -> Result<Outcome, CliError> {
    let done = match answer.answer {
        Some(workers::worker_answer::Answer::Done(done)) => done,
        Some(workers::worker_answer::Answer::Refused(refused)) => {
            return Err(worker_refusal(refused, role, ctx.zone))
        }
        None | Some(workers::worker_answer::Answer::Said(_)) => {
            return Err(CliError::EmptyAnswer {
                call: "worker_answer".to_owned(),
            })
        }
    };
    let mut said = String::new();
    if let Some(other) = beside {
        said.push_str(&format!(
            "note: {} runs already, and this opens another worker; resume it with \"ctxloom worker resume {}\" if you meant that one\n",
            plain::line(&other),
            plain::line(&other)
        ));
    }
    for note in &done.notes {
        said.push_str(&format!("note: {}\n", plain::line(note)));
    }
    if done.run.is_empty() {
        return Ok(Outcome {
            code: 0,
            stdout: format!(
                "{worker} goes on in the background, as a child. Write to it with \"ctxloom worker send {worker}\".\n",
                worker = plain::line(&done.worker)
            ),
            stderr: said,
        });
    }
    if !said.is_empty() && ctx.runner.say(&said) {
        said.clear();
    }
    let end = ctx.runner.run_own(OwnOrder {
        worker: done.worker,
        session: done.session,
        run: done.run,
        record: PathBuf::from(done.record),
        directory: ctx.directory.clone(),
        noted: done.notes,
    })?;
    if !end.said.is_empty() {
        said.push_str(&end.said);
        if !said.ends_with('\n') {
            said.push('\n');
        }
    }
    Ok(Outcome {
        code: end.code,
        stdout: String::new(),
        stderr: said,
    })
}

/// A refusal of the workers' door as the error that says it.
fn worker_refusal(refused: workers::Refused, role: &str, zone: &dyn Zone) -> CliError {
    match refused.code.as_str() {
        "worker-in-use" => CliError::WorkerInUse {
            worker: refused.worker,
            since: time(
                Some(&prost_types::Timestamp {
                    seconds: refused.since,
                    nanos: 0,
                }),
                zone,
            ),
            place: if refused.place.is_empty() {
                THIS_MACHINE.to_owned()
            } else {
                refused.place
            },
        },
        "no-such-worker" => CliError::NoSuchWorker {
            worker: refused.worker,
        },
        "directory-gone" => CliError::DirectoryGone {
            worker: refused.worker,
            directory: refused.names.first().cloned().unwrap_or_default(),
        },
        "is-closed" => CliError::IsClosed {
            worker: refused.worker,
        },
        "stopped-before-started" => CliError::StoppedBeforeStarted {
            worker: refused.worker,
        },
        "old-agent-runs" => CliError::OldAgentRuns {
            worker: refused.worker,
            place: refused.detail,
        },
        "store-is-damaged" => CliError::RecordDamaged {
            worker: refused.worker,
        },
        "not-clearable" => CliError::NotClearable {
            worker: refused.worker,
        },
        _ => crate::one_off::refused_open(
            door_proto::sessiondoor::v1::Refused {
                code: refused.code,
                role: String::new(),
                roles: refused.names,
                // A refusal that has no detail still says why, and what to do.
                detail: if refused.detail.is_empty() {
                    refused.advice
                } else {
                    refused.detail
                },
            },
            role,
        ),
    }
}

/// `ctxloom worker resume NAME`.
async fn resume(ctx: &Context<'_>, name: &str) -> Result<Outcome, CliError> {
    needs_terminal(ctx, "worker resume")?;
    // A name that begins one worker is that worker, as it always was; the door gets the whole name.
    let named = worker_named(ctx, name).await?;
    // A worker of the new core is asked first; one that it does not have is one of the old core.
    let answer = ctx
        .sessions
        .door_resume(workers::ResumeWorkerRequest {
            call_id: (ctx.new_id)(),
            worker: named.clone(),
            may_miss: false,
        })
        .await;
    let not_new = match &answer {
        Ok(workers::WorkerAnswer {
            answer: Some(workers::worker_answer::Answer::Refused(r)),
        }) => r.code == "no-such-worker",
        Err(CliError::EmptyAnswer { .. }) => true,
        _ => false,
    };
    if !not_new {
        return own_start(ctx, answer?, "", None);
    }
    let worker = named;
    let answer = ctx
        .desk
        .resume_worker(wire::ResumeWorkerRequest {
            call_id: (ctx.new_id)(),
            worker,
            directory: ctx.directory.display().to_string(),
        })
        .await?;
    hand_over(
        ctx,
        unwrap_answer!(ctx.zone, answer, resume_worker_answer, Started)?,
    )
}

fn needs_terminal(ctx: &Context<'_>, command: &str) -> Result<(), CliError> {
    if ctx.terminal {
        Ok(())
    } else {
        Err(CliError::NeedsTerminal {
            command: command.to_owned(),
        })
    }
}

/// The seam: the order is the daemon's, the agent is the runner's.
fn hand_over(ctx: &Context<'_>, started: wire::Started) -> Result<Outcome, CliError> {
    let mut stderr = String::new();
    if started.prompts_off {
        let role = started
            .order
            .as_ref()
            .and_then(|o| o.loadout.as_ref())
            .map(|l| l.role.as_str())
            .unwrap_or_default();
        stderr.push_str(&format!(
            "note: the role {} has its permission prompts off, and the setting allows that on the host\n",
            plain::line(role)
        ));
    }
    for note in &started.notes {
        stderr.push_str(&format!("note: {}\n", plain::line(note)));
    }
    // A child goes on in the background, as a child: the daemon started it, and this terminal has nothing to run.
    let Some(order) = started.order else {
        return Ok(Outcome {
            code: 0,
            stdout: format!(
                "{worker} goes on in the background, as a child. Write to it with \"ctxloom worker send {worker}\".\n",
                worker = plain::line(&started.worker)
            ),
            stderr,
        });
    };
    // What the person is told at the start is said at the start, not when the agent has ended.
    if !stderr.is_empty() && ctx.runner.say(&stderr) {
        stderr.clear();
    }
    let code = ctx.runner.run(order)?;
    Ok(Outcome {
        code: u8::try_from(code).unwrap_or(REFUSED),
        stdout: String::new(),
        stderr,
    })
}

// --- worker ------------------------------------------------------------------------------------------------------------------------

/// `ctxloom worker ...`
pub async fn worker(ctx: &Context<'_>, command: WorkerCommand) -> Outcome {
    finished(worker_inner(ctx, command).await)
}

async fn worker_inner(ctx: &Context<'_>, command: WorkerCommand) -> Result<Outcome, CliError> {
    match command {
        WorkerCommand::List => {
            let mut rows = ctx
                .desk
                .list_workers(wire::ListWorkersRequest {})
                .await?
                .workers;
            let mut new = new_lines(ctx).await?;
            new.sort_by(|a, b| a.name.cmp(&b.name));
            rows.extend(new.iter().map(row_of_line));
            Ok(Outcome::done(render::worker_list(
                &rows, ctx.now, ctx.zone, ctx.json,
            )))
        }
        WorkerCommand::Show { name } => {
            let worker = worker_named(ctx, &name).await?;
            if is_new(ctx, &worker).await? {
                let shown = show_new(ctx, &worker).await?;
                return Ok(Outcome::done(render::worker_show(
                    &shown, ctx.now, ctx.zone, ctx.json,
                )));
            }
            let answer = ctx
                .desk
                .show_worker(wire::ShowWorkerRequest { worker })
                .await?;
            let shown = unwrap_answer!(ctx.zone, answer, show_worker_answer, Shown)?;
            Ok(Outcome::done(render::worker_show(
                &shown, ctx.now, ctx.zone, ctx.json,
            )))
        }
        WorkerCommand::Resume { name } => resume(ctx, &name).await,
        WorkerCommand::Send {
            name,
            way,
            text,
            id,
        } => send(ctx, &name, way.into(), text, id).await,
        WorkerCommand::Stop { name } => stop(ctx, &name).await,
        WorkerCommand::Clear { name } => clear(ctx, &name).await,
        WorkerCommand::Retitle { name, text } => retitle(ctx, &name, text).await,
        WorkerCommand::Close {
            name,
            with_children,
        } => {
            let worker = worker_named(ctx, &name).await?;
            if is_new(ctx, &worker).await? {
                let answer = ctx
                    .sessions
                    .door_close(workers::CloseRequest {
                        call_id: (ctx.new_id)(),
                        worker: worker.clone(),
                        with_children,
                    })
                    .await?;
                door_done(ctx, answer)?;
                let closed = wire::close_worker_answer::Closed {
                    worker,
                    ..Default::default()
                };
                return Ok(Outcome::done(closed_text(&closed, ctx.json)));
            }
            let answer = ctx
                .desk
                .close_worker(wire::CloseWorkerRequest {
                    call_id: (ctx.new_id)(),
                    worker,
                    with_children,
                })
                .await?;
            let closed = unwrap_answer!(ctx.zone, answer, close_worker_answer, Closed)?;
            Ok(Outcome::done(closed_text(&closed, ctx.json)))
        }
        WorkerCommand::Transcript {
            how: Some(TranscriptCommand::Watch { name }),
            ..
        } => {
            let mut shown = String::new();
            watch(ctx, &name, &mut |text| shown.push_str(text)).await?;
            Ok(Outcome::done(shown))
        }
        WorkerCommand::Transcript {
            name,
            how: Some(TranscriptCommand::Show { name: shown }),
        } => show_transcript(ctx, name.unwrap_or(shown)).await,
        WorkerCommand::Transcript {
            name: Some(name), ..
        } => show_transcript(ctx, name).await,
        WorkerCommand::Transcript {
            name: None,
            how: None,
        } => Err(CliError::NoWorkerGiven),
    }
}

/// What a watch holds between its calls: the worker, what was shown (the daemon's cursor) and whether the output is at the start of a
/// line. Kept by whoever calls again, also with another desk: a daemon that came back is another connection.
#[derive(Clone, Debug, Default)]
pub struct Following {
    worker: String,
    cursor: wire::WatchCursor,
    at_start: bool,
}

impl Following {
    /// A watch of the worker that `name` names, from the start of the turn that runs.
    pub async fn of(ctx: &Context<'_>, name: &str) -> Result<Following, CliError> {
        Ok(Following {
            worker: worker_named(ctx, name).await?,
            cursor: wire::WatchCursor::default(),
            at_start: true,
        })
    }
}

/// `ctxloom worker transcript watch NAME`, shown as it comes: each thing the daemon says follows is given to `out` and nothing is kept.
/// It asks with the cursor of the last answer, and with the same one again when the daemon is gone; it ends when the worker is closed.
pub async fn watch(
    ctx: &Context<'_>,
    name: &str,
    out: &mut (dyn FnMut(&str) + Send),
) -> Result<(), CliError> {
    let mut following = Following::of(ctx, name).await?;
    loop {
        match watch_on(ctx, &mut following, out).await {
            Err(CliError::DaemonGone { .. }) => {
                // The daemon may be starting again: what was shown stays shown, and the same cursor is asked with.
                tokio::time::sleep(WATCH_PAUSE).await;
            }
            done => return done,
        }
    }
}

/// Follows on `ctx`'s desk until the worker is closed. When the desk gives up on a daemon that is gone it says so and leaves `following`
/// where it was, so that the caller asks again, on a desk of the daemon that serves then.
pub async fn watch_on(
    ctx: &Context<'_>,
    following: &mut Following,
    out: &mut (dyn FnMut(&str) + Send),
) -> Result<(), CliError> {
    loop {
        let answer = ctx
            .desk
            .watch_worker(wire::WatchRequest {
                worker: following.worker.clone(),
                cursor: Some(following.cursor.clone()),
            })
            .await?;
        let watched = unwrap_answer!(ctx.zone, answer, watch_answer, Watched)?;
        for item in watched.items {
            match item.item {
                Some(wire::watch_item::Item::Piece(text)) => {
                    out(&render::watched_piece(&text, ctx.json));
                    following.at_start = text.ends_with('\n');
                }
                Some(wire::watch_item::Item::Turn(turn)) => {
                    out(&render::watched_turn(&turn, following.at_start, ctx.json));
                    following.at_start = true;
                }
                Some(wire::watch_item::Item::Left(_)) => {
                    out(&render::watched_left(
                        &following.worker,
                        following.at_start,
                        ctx.json,
                    ));
                    following.at_start = true;
                }
                Some(wire::watch_item::Item::Closed(_)) => {
                    out(&render::watched_closed(following.at_start, ctx.json));
                    return Ok(());
                }
                None => {}
            }
        }
        if let Some(cursor) = watched.cursor {
            following.cursor = cursor;
        }
    }
}

/// How long a watch waits before it asks a daemon that was gone again.
const WATCH_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

async fn show_transcript(ctx: &Context<'_>, name: String) -> Result<Outcome, CliError> {
    let worker = worker_named(ctx, &name).await?;
    let answer = ctx
        .desk
        .transcript(wire::TranscriptRequest { worker })
        .await?;
    let done = unwrap_answer!(ctx.zone, answer, transcript_answer, Transcribed)?;
    Ok(Outcome::done(render::transcript(
        &done.turns,
        done.behind,
        ctx.json,
    )))
}

async fn send(
    ctx: &Context<'_>,
    name: &str,
    way: Way,
    text: Option<String>,
    id: Option<String>,
) -> Result<Outcome, CliError> {
    let text = match text {
        Some(text) if text != "-" => text,
        _ if ctx.stdin.is_terminal() => return Err(CliError::NoText),
        _ => {
            let read = ctx
                .stdin
                .read_all()
                .map_err(|e| CliError::StdinUnreadable {
                    ext_err_txt: e.to_string(),
                })?;
            // A text that ends a line does not carry the line's end.
            let trimmed = read.strip_suffix('\n').unwrap_or(&read).to_owned();
            if trimmed.is_empty() {
                return Err(CliError::NoText);
            }
            trimmed
        }
    };
    let worker = worker_named(ctx, name).await?;
    if is_new(ctx, &worker).await? {
        let id = id.unwrap_or_else(|| (ctx.new_id)());
        let answer = ctx
            .sessions
            .door_send(workers::SendRequest {
                call_id: id.clone(),
                worker: worker.clone(),
                text,
                way: match way {
                    Way::Unspecified | Way::Wake => "wake",
                    Way::Steer => "steer",
                    Way::Urgent => "urgent",
                    Way::Interrupt => "interrupt",
                }
                .to_owned(),
            })
            .await?;
        door_done(ctx, answer)?;
        if ctx.json {
            return Ok(Outcome::done(render::pretty(&serde_json::json!({
                "worker": worker, "message": id, "resumed": false,
            }))));
        }
        return Ok(Outcome::done(format!(
            "sent {} to {}\n",
            plain::line(&id),
            plain::line(&worker)
        )));
    }
    let answer = ctx
        .desk
        .send_to_worker(wire::SendRequest {
            call_id: id.unwrap_or_else(|| (ctx.new_id)()),
            worker: worker.clone(),
            way: way as i32,
            text,
        })
        .await?;
    let sent = unwrap_answer!(ctx.zone, answer, send_answer, Sent)?;
    if ctx.json {
        return Ok(Outcome::done(render::pretty(&serde_json::json!({
            "worker": worker, "message": sent.message_id, "resumed": sent.resumed,
        }))));
    }
    let resumed = if sent.resumed {
        "; it was stopped, and starts again"
    } else {
        ""
    };
    Ok(Outcome::done(format!(
        "sent {} to {}{resumed}\n",
        plain::line(&sent.message_id),
        plain::line(&worker)
    )))
}

async fn stop(ctx: &Context<'_>, name: &str) -> Result<Outcome, CliError> {
    let worker = worker_named(ctx, name).await?;
    if is_new(ctx, &worker).await? {
        let answer = ctx
            .sessions
            .door_stop(workers::NamedRequest {
                call_id: (ctx.new_id)(),
                worker: worker.clone(),
            })
            .await?;
        let done = door_done(ctx, answer)?;
        if !done.had_run {
            if ctx.json {
                return Ok(Outcome::done(render::pretty(
                    &serde_json::json!({"worker": worker, "stopped": false, "run": "none"}),
                )));
            }
            return Ok(Outcome::done(format!(
                "{} has no run of it to stop\n",
                plain::line(&worker)
            )));
        }
        if !done.over {
            return Err(CliError::StopNotOver { worker });
        }
        if ctx.json {
            return Ok(Outcome::done(render::pretty(
                &serde_json::json!({"worker": worker, "stopped": true}),
            )));
        }
        return Ok(Outcome::done(format!("stopped {}\n", plain::line(&worker))));
    }
    let answer = ctx
        .desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: (ctx.new_id)(),
            worker: worker.clone(),
        })
        .await?;
    let asked = unwrap_answer!(ctx.zone, answer, stop_worker_answer, Asked)?;
    // What was wanted is already so: the worker said it had no run to stop. What the list shows is a projection that may be behind,
    // and is not what decides; this only says what the worker answered.
    if !asked.had_run {
        if ctx.json {
            return Ok(Outcome::done(render::pretty(
                &serde_json::json!({"worker": worker, "stopped": false, "run": "none"}),
            )));
        }
        return Ok(Outcome::done(format!(
            "{} has no run of it to stop\n",
            plain::line(&worker)
        )));
    }
    let waited = ctx
        .desk
        .wait_stopped(wire::WaitStoppedRequest {
            worker: worker.clone(),
        })
        .await?;
    let waited = unwrap_answer!(ctx.zone, waited, wait_stopped_answer, Waited)?;
    if !waited.over {
        return Err(CliError::StopNotOver { worker });
    }
    if ctx.json {
        return Ok(Outcome::done(render::pretty(
            &serde_json::json!({"worker": worker, "stopped": true}),
        )));
    }
    Ok(Outcome::done(format!("stopped {}\n", plain::line(&worker))))
}

async fn clear(ctx: &Context<'_>, name: &str) -> Result<Outcome, CliError> {
    let worker = worker_named(ctx, name).await?;
    if is_new(ctx, &worker).await? {
        let answer = ctx
            .sessions
            .door_clear(workers::NamedRequest {
                call_id: (ctx.new_id)(),
                worker: worker.clone(),
            })
            .await?;
        let done = door_done(ctx, answer)?;
        if ctx.json {
            return Ok(Outcome::done(render::pretty(&serde_json::json!({
                "worker": worker, "cleared": true,
                "run": if done.had_run { "ends with its turn" } else { "none" },
            }))));
        }
        let then = if done.had_run {
            "its run ends when its turn has, and its next conversation begins empty"
        } else {
            "it has no run, and its next conversation begins empty"
        };
        return Ok(Outcome::done(format!(
            "clearing {}: {then}\n",
            plain::line(&worker)
        )));
    }
    let answer = ctx
        .desk
        .clear_worker(wire::ClearWorkerRequest {
            call_id: (ctx.new_id)(),
            worker: worker.clone(),
        })
        .await?;
    let asked = unwrap_answer!(ctx.zone, answer, clear_worker_answer, Asked)?;
    if ctx.json {
        let mut said = serde_json::json!({"worker": worker, "cleared": true, "run": if asked.had_run { "ends with its turn" } else { "none" }});
        if asked.waits {
            said["confirmed"] = serde_json::json!(false);
        }
        return Ok(Outcome::done(render::pretty(&said)));
    }
    let then = if asked.had_run {
        "its run ends when its turn has, and its next conversation begins empty"
    } else {
        "it has no run, and its next conversation begins empty"
    };
    let not_yet = if asked.waits {
        "; the clear is recorded and will be carried out, but its run has not confirmed it yet"
    } else {
        ""
    };
    Ok(Outcome::done(format!(
        "clearing {}: {then}{not_yet}\n",
        plain::line(&worker)
    )))
}

async fn retitle(ctx: &Context<'_>, name: &str, text: Option<String>) -> Result<Outcome, CliError> {
    let worker = worker_named(ctx, name).await?;
    let answer = ctx
        .desk
        .retitle_worker(wire::RetitleWorkerRequest {
            call_id: (ctx.new_id)(),
            worker: worker.clone(),
            title: text.unwrap_or_default(),
        })
        .await?;
    let done = unwrap_answer!(ctx.zone, answer, retitle_worker_answer, Done)?;
    if ctx.json {
        return Ok(Outcome::done(render::pretty(
            &serde_json::json!({"worker": worker, "set": done.set, "asked": done.asked}),
        )));
    }
    let said = match (done.set, done.asked) {
        (true, _) => "its title is set, and stays until its next clear",
        (_, true) => "a new title is asked of the model",
        _ => "nothing was changed: the text said nothing, or the conversation has no first message to make a title from",
    };
    Ok(Outcome::done(format!("{}: {said}\n", plain::line(&worker))))
}

fn closed_text(closed: &wire::close_worker_answer::Closed, json: bool) -> String {
    if json {
        return render::pretty(&serde_json::json!({
            "worker": closed.worker,
            "kept_worktree": (!closed.kept_worktree.is_empty()).then_some(&closed.kept_worktree),
            "kept_ignored": closed.kept_ignored,
            "worktree_not_removed": closed.not_removed.as_ref().map(not_removed_json),
            "children": closed.children.iter().map(|c| serde_json::json!({
                "worker": c.worker,
                "kept_worktree": (!c.kept_worktree.is_empty()).then_some(&c.kept_worktree),
                "kept_ignored": c.kept_ignored,
                "worktree_not_removed": c.not_removed.as_ref().map(not_removed_json),
            })).collect::<Vec<_>>(),
        }));
    }
    let mut out = String::new();
    // The children come first, as they were closed: the deepest first.
    for child in &closed.children {
        out.push_str(&closed_line(
            &child.worker,
            &child.kept_worktree,
            &child.kept_ignored,
            child.not_removed.as_ref(),
        ));
    }
    out.push_str(&closed_line(
        &closed.worker,
        &closed.kept_worktree,
        &closed.kept_ignored,
        closed.not_removed.as_ref(),
    ));
    out
}

fn not_removed_json(n: &wire::close_worker_answer::NotRemoved) -> serde_json::Value {
    serde_json::json!({"folder": n.folder, "why": n.why})
}

/// One closed worker, and where its worktree is kept if it is, with the small ignored files that keep it when they do.
fn closed_line(
    worker: &str,
    kept_worktree: &str,
    kept_ignored: &[String],
    not_removed: Option<&wire::close_worker_answer::NotRemoved>,
) -> String {
    let mut out = format!("closed {}\n", plain::line(worker));
    if let Some(n) = not_removed {
        out.push_str(&format!(
            "its worktree {} could not be removed: {}. The worker is closed all the same; look at the reason, and when it is mended remove the folder itself, {} (git may have given up its entry for it already; \"git worktree prune\" clears one that is left)\n",
            plain::line(&n.folder),
            plain::line(&n.why),
            plain::line(&n.folder)
        ));
        return out;
    }
    if kept_worktree.is_empty() {
        return out;
    }
    if kept_ignored.is_empty() {
        out.push_str(&format!(
            "its worktree {} is kept, because something in it is not committed\n",
            plain::line(kept_worktree)
        ));
    } else {
        let named: Vec<String> = kept_ignored.iter().map(|f| plain::line(f)).collect();
        out.push_str(&format!(
            "its worktree {} is kept, because small files that version control ignores are in it: {}\n",
            plain::line(kept_worktree),
            named.join(", ")
        ));
    }
    out
}

// --- inbox ---------------------------------------------------------------------------------------------------------------------------

/// `ctxloom inbox ...`; no command is `list`.
pub async fn inbox(ctx: &Context<'_>, command: Option<InboxCommand>) -> Outcome {
    finished(inbox_inner(ctx, command.unwrap_or(InboxCommand::List { all: false })).await)
}

async fn inbox_inner(ctx: &Context<'_>, command: InboxCommand) -> Result<Outcome, CliError> {
    match command {
        InboxCommand::List { all } => {
            let listed = ctx
                .desk
                .list_inbox(wire::ListInboxRequest { ended: all })
                .await?;
            Ok(Outcome::done(render::inbox_list(
                &listed.entries,
                ctx.zone,
                ctx.json,
            )))
        }
        InboxCommand::Show { name } => {
            let name = entry_named(ctx, &name).await?;
            let answer = ctx.desk.show_entry(wire::ShowEntryRequest { name }).await?;
            let shown = unwrap_answer!(ctx.zone, answer, show_entry_answer, Shown)?;
            Ok(Outcome::done(render::inbox_show(
                &shown, ctx.zone, ctx.json,
            )))
        }
        InboxCommand::Answer { name, answer } => {
            let name = entry_named(ctx, &name).await?;
            let done = ctx
                .desk
                .answer_entry(wire::AnswerEntryRequest {
                    call_id: (ctx.new_id)(),
                    name,
                    answer,
                })
                .await?;
            entry_done(ctx, done, "answered")
        }
        InboxCommand::Resend { name } => {
            let name = entry_named(ctx, &name).await?;
            let done = ctx
                .desk
                .resend_entry(wire::ResendEntryRequest {
                    call_id: (ctx.new_id)(),
                    name,
                })
                .await?;
            entry_done(ctx, done, "sent again")
        }
        InboxCommand::Dismiss { name } => {
            let name = entry_named(ctx, &name).await?;
            let done = ctx
                .desk
                .dismiss_entry(wire::DismissEntryRequest {
                    call_id: (ctx.new_id)(),
                    name,
                })
                .await?;
            entry_done(ctx, done, "dismissed")
        }
    }
}

fn entry_done(
    ctx: &Context<'_>,
    answer: wire::EntryAnswer,
    said: &str,
) -> Result<Outcome, CliError> {
    let done = unwrap_answer!(ctx.zone, answer, entry_answer, Done)?;
    if done.late {
        return Err(CliError::AnswerLate { entry: done.name });
    }
    if ctx.json {
        return Ok(Outcome::done(render::pretty(&serde_json::json!({
            "name": done.name, "done": said, "waits": done.waits,
        }))));
    }
    let waits = if done.waits {
        "; it is recorded, and passed on when the runner can be reached"
    } else {
        ""
    };
    Ok(Outcome::done(format!(
        "{said} {}{waits}\n",
        plain::line(&done.name)
    )))
}

// --- config and the daemon ----------------------------------------------------------------------------------------------------------------

/// `ctxloom config show`: asks the daemon, which reads the files.
pub async fn config(ctx: &Context<'_>, command: ConfigCommand) -> Outcome {
    let ConfigCommand::Show = command;
    finished(
        async {
            let answer = ctx.desk.show_settings(wire::ShowSettingsRequest {}).await?;
            let shown = unwrap_answer!(ctx.zone, answer, show_settings_answer, Settings)?;
            Ok(Outcome::done(render::settings(&shown.settings, ctx.json)))
        }
        .await,
    )
}

/// The daemon's side of `daemon stop`, asked of a daemon that serves: ends its agents if asked, and says how many run still.
/// The supervisor's stop, which ends the daemon itself, follows it.
pub async fn daemon_stop(ctx: &Context<'_>, with_agents: bool) -> Outcome {
    finished(
        async {
            let answer = ctx
                .desk
                .stop_daemon(wire::StopDaemonRequest {
                    call_id: (ctx.new_id)(),
                    with_agents,
                })
                .await?;
            let stopped = unwrap_answer!(ctx.zone, answer, stop_daemon_answer, Stopped)?;
            Ok(Outcome::done(agents_text(&stopped, with_agents, ctx.json)))
        }
        .await,
    )
}

fn agents_text(
    stopped: &wire::stop_daemon_answer::Stopped,
    with_agents: bool,
    json: bool,
) -> String {
    if json {
        return render::pretty(&serde_json::json!({
            "agents_ended": stopped.ended, "agents_running": stopped.running,
        }));
    }
    let many = |n: u32| if n == 1 { "agent" } else { "agents" };
    match (with_agents, stopped.running) {
        (true, 0) => format!(
            "ended {} {}; none run still\n",
            stopped.ended,
            many(stopped.ended)
        ),
        (true, n) => format!(
            "ended {} {}; {n} {} run still\n",
            stopped.ended,
            many(stopped.ended),
            many(n)
        ),
        (false, 0) => "no agents run\n".to_owned(),
        (false, n) => format!(
            "{n} {} go on running; \"daemon stop --with-agents\" ends them too\n",
            many(n)
        ),
    }
}

#[cfg(test)]
#[path = "commands.test.rs"]
mod tests;
