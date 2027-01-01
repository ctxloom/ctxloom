//! The child-engine port (daemon design D15, D23): a LONG-LIVED child agent
//! the caller converses with, one engine process carrying many turns.
//!
//! Where [`crate::Engine`] gives the command of ONE turn (a process per turn),
//! a [`ChildEngine`] starts a child that stays: the caller sends it messages
//! with a [`MessageDelivery`] (D12), interrupts its turn, clears its conversation
//! (D16, D17: the engine's own clear, a native-id rotation in the same
//! session) and ends it, and hears what came of each turn as
//! [`ChildObservation`]s. Each engine's adapter speaks its engine's own
//! protocol behind it (claude: stream-json over stdin and stdout).
//!
//! The observations are the turn's OUTCOME, the engine's native id and its
//! rotation, never the conversation: a child's words are its hooks' to record
//! (owner ruling 51), and nothing here is a transcript.
//!
//! Turns are keyed by the ids of the messages they carry (D28's model sheet):
//! a turn's [`ChildObservation::TurnStarted`] and
//! [`ChildObservation::TurnEnded`] name every message it was given.
//!
//! The port is synchronous, as the rest of the run ports: the control is
//! usable from any thread while another reads the observations.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};

use crate::engine::{EngineError, TurnOutcome};
use crate::launch::{Launch, Stdio};
use crate::launcher::{Exit, LaunchFailure, RunnerLauncher, TurnCommand};
use agent_feed_port::{AgentFeed, Cause, FeedError, MessageDelivery};

/// How a child's requests for permission are answered (an engine that asks
/// over its protocol, as opencode's ACP `session/request_permission`): no
/// human is there to ask. Each answer is for the one request, never
/// "always". The agent's permission posture says which; none refuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChildPermissions {
    /// Refused (fail closed): the engine goes on without.
    #[default]
    Refuse,
    /// Allowed.
    Allow,
}

/// What a child is started with: a turn request's settings, with no prompt
/// (the child is given its messages later).
#[derive(Clone, PartialEq, Eq)]
pub struct ChildSpec {
    /// The session home's absolute path.
    pub home: String,
    /// The context file [`crate::Engine::prepare`] named.
    pub context_path: String,
    /// The caller's environment: the engine passes on only what it allows.
    pub env: BTreeMap<String, String>,
    /// The user's own home, as the composition root resolved it once (the
    /// platform's home variable); none when unset. What `session_home: host`
    /// gives the engine, as [`crate::TurnRequest::user_home`].
    pub user_home: Option<String>,
    pub cwd: Option<String>,
    /// The model to run; empty names none.
    pub model: String,
    /// The effort level to run at; empty names none.
    pub effort: String,
    /// How the config says the engine is run.
    pub settings: crate::settings::EngineSettings,
    /// The engine's own session to continue (a child started again after its
    /// process ended).
    pub resume: Option<String>,
    /// The native session id to start a NEW conversation under (D17a: a
    /// clear by restart, with a fresh id). Never with `resume`. An engine
    /// that names its own sessions (opencode) has none to take.
    pub session_id: Option<String>,
    /// How the engine's permission requests are answered.
    pub permissions: ChildPermissions,
}

impl fmt::Debug for ChildSpec {
    /// The environment's names alone: a spec is logged, no value of it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildSpec")
            .field("home", &self.home)
            .field("context_path", &self.context_path)
            .field("env", &crate::hook::RedactedEnv(&self.env))
            .field("user_home", &self.user_home)
            .field("cwd", &self.cwd)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("settings", &self.settings)
            .field("resume", &self.resume)
            .field("session_id", &self.session_id)
            .field("permissions", &self.permissions)
            .finish()
    }
}

/// What the caller hears from a child, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildObservation {
    /// The engine is up and named its own session id.
    Started { native_id: String },
    /// The engine wrote this piece of text in the turn that runs, as far as its
    /// program shows it (claude: a `text_delta` of the turn's own, not a
    /// subagent's). The turn's end holds the whole.
    Said { text: String },
    /// The engine began the turn that carries these messages (claude: the
    /// echo of the message it was given).
    TurnStarted { message_ids: Vec<String> },
    /// The turn that carried these messages is over (an interrupted one is
    /// [`crate::FailureClass::Interrupted`]). A turn the engine began of its
    /// own names no message.
    TurnEnded {
        message_ids: Vec<String>,
        outcome: TurnOutcome,
    },
    /// The provider refused for its usage limit, and the program said so on its stream (claude: a `rate_limit_event` whose status
    /// is `rejected`). `resets_at` is when it lifts, in seconds since the epoch, where the program named it. Whether the turn
    /// goes on by itself or ends is told by what follows, not by this.
    LimitReached { resets_at: Option<u64> },
    /// The engine answered an interrupt: whether it took it.
    InterruptAnswered { accepted: bool },
    /// A clear is done: the conversation starts over under `native_id`, the
    /// engine's new session id (record it as the session's rotation, D17).
    /// `None` when the engine reported no reset.
    Cleared { native_id: Option<String> },
    /// The engine's process is over; nothing follows. `detail` is the start
    /// of what it wrote on stderr, bounded.
    Exited { exit: Exit, detail: String },
}

/// What one line of a child's own words, or one hook of a terminal, says of a turn: pure, asks nobody whether a turn runs, and keeps
/// nothing. What a word means in its time is the run's to say (an echo outside a turn is nothing; an `Idle` for a turn that is over is
/// nothing). Measured with Claude Code 2.1.358.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnWord {
    /// A turn began. A child: `init`, naming the messages it takes (none for a turn of its own, say after a background command).
    /// A terminal: `UserPromptSubmit`, naming those that stand in its text, and the `prompt_id`.
    Started {
        message_ids: Vec<String>,
        prompt_id: String,
        native_id: Option<String>,
    },
    /// A child echoed a message it submitted (`isReplay`). In a turn, of a message not yet taken: that one joined. Outside a turn
    /// it is nothing: the bare echo of a repeat. The run says which.
    Echoed { message_id: String },
    /// A turn ended: everything that had begun is over. A child: the ids its `result` names. A terminal: `prompt_id`.
    Ended {
        message_ids: Vec<String>,
        prompt_id: String,
        outcome: TurnOutcome,
        /// A child's `error_during_execution` with no API status: a turn that ctxloom asked to stop ends so, and the run, which knows
        /// whether a cut was asked, says whether it was cut.
        during_execution: bool,
    },
    /// A terminal's `Notification` `idle_prompt`: the program's own word that it has been idle for about 60 seconds. It ends the turn
    /// of `prompt_id` if that still runs for us.
    Idle { prompt_id: String },
    /// The provider refused for its usage limit; `resets_at` is when it lifts, in seconds since the epoch, if the program said.
    Limit { resets_at: Option<u64> },
}

/// How an ended child went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub exit: Exit,
    /// The messages that were held and never handed to the engine: still
    /// owed, for the caller to deliver elsewhere or drop.
    pub undelivered: Vec<String>,
}

/// A running child, steered from any thread. What it is told, a message or
/// a clear, goes through its [`AgentFeed`] and needs a `Recorded`.
pub trait ChildControl: AgentFeed {
    /// The engine process's id, from the spawn.
    fn pid(&self) -> u32;

    /// Ask the turn in flight to stop, as the page `cause` asked it (a
    /// `StopRequested`). False when there was none to ask (or it was already
    /// asked).
    fn interrupt(&self, cause: &Cause) -> Result<bool, ChildError>;

    /// End the child: a turn in flight is interrupted, the engine's input is
    /// closed, and it gets `grace` to exit before its whole tree is stopped.
    /// `cause` is the recorded page that asked it (a `StopRequested`, a
    /// `RestartOwed`, the run's end); none when nothing recorded asks it (the
    /// daemon's own drain or exit). Later calls refuse [`FeedError::Closed`].
    fn end(&self, grace: Duration, cause: Option<&Cause>) -> Result<Ended, ChildError>;
}

/// A started child: its control, and what it says, until it exits.
pub struct StartedChild {
    pub control: Box<dyn ChildControl>,
    /// Ends after [`ChildObservation::Exited`].
    pub observations: Box<dyn Iterator<Item = ChildObservation> + Send>,
}

impl fmt::Debug for StartedChild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartedChild")
            .field("pid", &self.control.pid())
            .finish_non_exhaustive()
    }
}

/// An engine that runs long-lived children.
///
/// A child is started in two halves (T10): its engine's [`command`]
/// (`ChildEngine::command`), which the one launch (`run_launcher::launch_of`)
/// makes into a [`Launch`] (the permits applied, the program found, the
/// command measured), and the [`start`](ChildEngine::start) of that launch,
/// which only spawns it and speaks the engine's protocol.
///
/// [`command`]: ChildEngine::command
pub trait ChildEngine: Send + Sync {
    /// The child's command, as the engine builds it from `spec`: no permit
    /// applied, its program as configured. An `Err` is why it cannot be
    /// planned.
    fn command(&self, spec: &ChildSpec) -> Result<TurnCommand, ChildError>;

    /// The protocol the child speaks on its stdin and stdout.
    fn stdio(&self) -> Stdio;

    /// Whether the engine names its own sessions: a child it starts is
    /// bound to the id the engine answers first (`session/new`), and a
    /// `session_id` set in its spec is ignored. An engine that accepts a
    /// chosen id (claude's `--session-id`) says false, and the id its report
    /// names must be the one set or resumed.
    fn names_own_session(&self) -> bool {
        false
    }

    /// Whether the engine's stream says nothing, not even that it has started, until it is first written to (claude's does not:
    /// its `init` comes with the first message). A runner cannot wait for such an engine to say it is ready before it gives
    /// it its first message: it knows the conversation it started the child in (`session_id`, or `resume`) and takes the
    /// engine for started once its process runs.
    fn silent_until_written(&self) -> bool {
        false
    }

    /// The deliveries the engine honours EXACTLY: each kind listed is mapped
    /// to the engine's native action that keeps its neutral meaning, and one
    /// left out is delivered as the nearest less urgent kind listed
    /// (`sessions::degraded`), so the list describes the engine's architecture
    /// and no adapter lowers anything itself (`.plan/delivery-priority-map.md`).
    /// Every engine takes at least [`MessageDelivery::Wake`].
    fn deliveries(&self) -> &'static [MessageDelivery];

    /// The permissions document a hosted child runs on, made from its
    /// agent's `document` for the engine (JSON text; none, none): the
    /// engine's own tools its grant denies it (`denied`, engine-neutral: owner
    /// ruling 2026-12-02, a child reaches its owner and delegates only
    /// through ctxloom, so an owned child's grant denies the engine's own
    /// messaging and subagents) are laid in, each as the engine names it. It
    /// is the document the child's run journals as its grant and its home is
    /// prepared with. An engine that has none of the tools named, or is
    /// denied none, hands the agent's document on as it is.
    fn permissions_document(
        &self,
        document: Option<&str>,
        denied: &[NativeTool],
    ) -> Option<String> {
        let _ = denied;
        document.map(str::to_string)
    }

    /// Start `launch`, the child `spec` planned, exactly as it is (its
    /// program, arguments, environment and directory), through `launcher`
    /// ([`RunnerLauncher::start_child`]: whatever runs it, the engine only
    /// converses over the pipes it is handed), conversed with as `spec`
    /// says. An `Err` started nothing.
    fn start(
        &self,
        spec: &ChildSpec,
        launch: &Launch,
        launcher: &dyn RunnerLauncher,
    ) -> Result<StartedChild, ChildError>;

    /// What one line of the child's stdout says of a turn: pure, with no state. A program whose adapter says nothing here is not
    /// served by a body that reads the words itself.
    fn word(&self, _line: &str) -> Option<TurnWord> {
        None
    }

    /// The line to write to the child's stdin for a message with this id, text and delivery: pure. `None`: the program takes
    /// nothing in that way.
    fn message_line(&self, _id: &str, _text: &str, _delivery: MessageDelivery) -> Option<String> {
        None
    }

    /// The line that asks the child to cut the turn that runs: pure. `None`: the program cannot be asked.
    fn interrupt_line(&self) -> Option<String> {
        None
    }
}

/// An engine's own tool a child's grant may deny it, named engine-neutrally:
/// each engine maps it to the tool it has (none, where it has none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTool {
    /// The engine's own subagents.
    Subagents,
    /// The engine's own messaging between agents.
    NativeMessaging,
    /// The engine's own question to the human.
    AskUser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildError {
    /// The child could not be planned (an effort level the engine does not
    /// take, a host home that is not there).
    Engine(EngineError),
    /// The engine's program could not be started.
    NotStarted {
        program: String,
        /// Whether trying again would fail the same way (a missing program).
        deterministic: bool,
        ext_err_txt: String,
    },
    /// The child could not be fed or ended: closed, unwritable, or asked for
    /// a delivery it cannot honour (its codes are `agent-feed-port`'s).
    Feed(FeedError),
    /// The engine's own report named another session than the one ctxloom
    /// set (`--session-id`) or resumed (`--resume`): it is never rebound.
    SessionMismatch { expected: String, named: String },
}

impl ChildError {
    /// The child of `program` that its launcher could not start.
    pub fn unstarted(program: &str, failure: LaunchFailure) -> ChildError {
        ChildError::NotStarted {
            program: program.to_string(),
            deterministic: failure.deterministic,
            ext_err_txt: failure.detail,
        }
    }
}

impl From<EngineError> for ChildError {
    fn from(error: EngineError) -> ChildError {
        ChildError::Engine(error)
    }
}

impl From<FeedError> for ChildError {
    fn from(error: FeedError) -> ChildError {
        ChildError::Feed(error)
    }
}

impl fmt::Display for ChildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An engine's or the feed's error has its own code and args, so its
        // words are its own too.
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ChildError {
    fn code(&self) -> &str {
        match self {
            ChildError::Engine(error) => error.code(),
            ChildError::NotStarted { .. } => run_ports_code!("child-not-started"),
            ChildError::Feed(error) => error.code(),
            ChildError::SessionMismatch { .. } => run_ports_code!("child-session-mismatch"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ChildError::Engine(error) => error.args(),
            ChildError::NotStarted {
                program,
                ext_err_txt,
                ..
            } => vec![
                ("program", program.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            ChildError::Feed(error) => error.args(),
            ChildError::SessionMismatch { expected, named } => vec![
                ("expected", expected.as_str().into()),
                ("named", named.as_str().into()),
            ],
        }
    }
}

/// One value of every error of this module, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ChildError::NotStarted {
            program: "claude".to_string(),
            deterministic: true,
            ext_err_txt: "No such file or directory (os error 2)".to_string(),
        }),
        Box::new(ChildError::SessionMismatch {
            expected: "0b1c5a52-6a39-5a0e-8d52-0e5f6f3a2d11".to_string(),
            named: "7d0e2b6c-1f3a-4c55-9a47-5b2d8c0e9f10".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "child.test.rs"]
mod tests;
