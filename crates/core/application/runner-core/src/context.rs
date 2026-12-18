//! What a runner is handed when it attaches (design 2.3, note 28): enough to
//! start, restart and end its engine, and to weather an outage, without the
//! daemon.

use std::collections::BTreeSet;
use std::time::Duration;

use run_ports::Launch;

/// A runner's launch context. It lives in memory only: the launch carries
/// secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchContext {
    /// The engine process to start, exactly as the daemon planned it.
    pub launch: Launch,
    pub face: Face,
    /// End the engine after its first turn: its input is closed at the
    /// turn's result.
    pub one_turn: bool,
    pub grant: Grant,
    pub restart: RestartPolicy,
    pub outage: Outage,
    /// Where the engine is told to write what a successor needs when the
    /// grace begins.
    pub resume_note: String,
    /// The engine session its report must name: the id set at the start
    /// (`--session-id`) or the one resumed (`--resume`). None for an engine
    /// that names its own sessions. A report naming another is a failed
    /// launch, never a rebind ([`crate::verified`]).
    pub expected_session: Option<String>,
}

/// How the engine is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The runner holds the engine's pipes: it feeds turns and steers.
    Driven,
    /// The engine owns a terminal a human uses (claude's or opencode's TUI):
    /// it is reached by wake and hooks only.
    UserFacing,
}

/// The permission set a session's agent runs under (design 5). Not
/// restrictive by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    /// The ctxloom tools the agent may see and call; `None` grants all.
    pub tools: Option<BTreeSet<String>>,
    /// The engine's own tools its `PreToolUse` hook blocks (claude's
    /// `Agent`, `SendMessage`).
    pub denied_native: BTreeSet<String>,
}

/// When an engine that ended on its own is started again (design 2.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartPolicy {
    pub mode: RestartMode,
    /// Restarts allowed within `window`.
    pub max: u32,
    pub window: Duration,
    /// The wait before the first restart in the window; each next one waits
    /// twice the last, up to `backoff_max`.
    pub backoff_first: Duration,
    pub backoff_max: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartMode {
    Never,
    OnCrash,
}

/// The daemon-outage settings (design 2.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outage {
    /// How long an outage lasts before the engine hears of it.
    pub notice_after: Duration,
    /// How long the engine has, from the warning, before it is killed.
    pub grace: Duration,
}

impl Default for Outage {
    /// What a launch context that carries no settings means: the engine
    /// hears of an outage after 30 seconds and has 5 minutes from then.
    /// Zero would warn and kill the engine on the first ticks of any sever.
    fn default() -> Outage {
        Outage {
            notice_after: Duration::from_secs(30),
            grace: Duration::from_secs(300),
        }
    }
}

/// What a runner holds of the daemon's absence (a hello's `outage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutageState {
    /// The daemon is attached.
    Attached,
    /// The daemon is gone and the engine has been told nothing yet.
    Detached,
    /// The engine was warned: the grace is running.
    Grace,
}
