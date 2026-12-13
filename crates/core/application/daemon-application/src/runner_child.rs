//! The control of a child a RUNNER hosts (session-runner design, step R4):
//! the daemon's stand-in for the engine's own control, each of whose methods
//! is a message down the attached runner's streams.
//!
//! The port is synchronous and the link is not, so nothing here waits for the
//! runner: a message the streams take is sent, and what came of it the runner
//! records as a fact (one push down, one fact up). A runner that is not
//! attached, or has not read what it was sent, takes nothing, and a send
//! hands its token back ([`Unsent`]) for a later round.

use std::sync::Arc;
use std::time::Duration;

use agent_feed_port::{
    AgentFeed, Cause, ChildMessage, Clearing, FeedError, MessageDelivery, Queued, Queueing,
    Recorded, Unsent,
};
use run_ports::{
    ChildControl, ChildEngine, ChildError, ChildSpec, Ended, Exit, Launch, RunnerLauncher, Token,
};
use runs_application::Identity;

/// What the daemon tells a runner about its child, each citing the recorded
/// page that asks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// Cut the turn in flight.
    Interrupt { cause: Cause },
    /// End the engine gracefully within `grace`; `cause` is none when
    /// nothing recorded asks it (the daemon's own drain or exit).
    Close {
        grace: Duration,
        cause: Option<Cause>,
    },
}

/// The streams of the runners attached to this daemon, by run: the serving
/// adapter's registry. Never waits: a runner that is not attached, or has not
/// read what it was sent, is refused with why
/// ([`FeedError::RunnerDetached`], [`FeedError::RunnerBacklogged`]).
pub trait RunnerStreams: Send + Sync {
    fn tell(&self, run: &str, down: Down) -> Result<(), FeedError>;
}

/// One child a runner is spawned to host, as the daemon planned its launch:
/// whom it speaks for, its engine and launch, and the bootstrap token it
/// exchanges for its attach key.
pub struct RunnerLaunch<'a> {
    pub who: &'a Identity,
    /// The run, as UUID text: what its streams are known by.
    pub run: &'a str,
    pub engine: &'a str,
    /// The child engine the launch was composed with: a runner in this
    /// process starts it, a runner process starts its own of `engine`.
    pub child: Arc<dyn ChildEngine>,
    pub spec: &'a ChildSpec,
    pub launch: &'a Launch,
    pub launcher: &'a dyn RunnerLauncher,
    /// Where the engine writes its transcripts: a bind names its
    /// conversation's there.
    pub transcripts: Option<String>,
    pub bootstrap: Token,
}

/// What hosts the daemon's driven children under runners (`hosting: runner`):
/// it spawns each child's runner, and its streams carry what the daemon tells
/// them.
pub trait RunnerHosts: Send + Sync {
    /// Spawn the runner of `launch`; the pid its engine runs under. An `Err`
    /// started nothing.
    fn spawn(&self, launch: RunnerLaunch<'_>) -> Result<u32, ChildError>;

    /// The streams of the runners it spawned.
    fn streams(&self) -> Arc<dyn RunnerStreams>;
}

/// A child hosted by the runner of `run`.
pub struct RunnerChild {
    run: String,
    pid: u32,
    streams: Arc<dyn RunnerStreams>,
}

impl RunnerChild {
    /// The child of `run`, whose runner's spawn gave `pid`.
    pub fn new(run: &str, pid: u32, streams: Arc<dyn RunnerStreams>) -> RunnerChild {
        RunnerChild {
            run: run.to_string(),
            pid,
            streams,
        }
    }
}

/// What a send to a runner-hosted child answers: its turns are the run feed's,
/// served to its runner, so the daemon pushes none.
pub(crate) const FED_BY_THE_FEED: &str =
    "a runner-hosted child is fed its turns and clears from the run feed";

impl AgentFeed for RunnerChild {
    /// Refused, the token handed back: a runner-hosted child's messages reach
    /// its runner as the run's queued turns, never as a push.
    fn send(
        &self,
        recorded: Recorded,
        queueing: &Queueing,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, Unsent> {
        let _ = (queueing, message, delivery);
        Err(Unsent {
            error: FeedError::Io {
                ext_err_txt: FED_BY_THE_FEED.to_string(),
            },
            recorded,
        })
    }

    /// Refused: a runner-hosted child's clear is an item of its run feed (a
    /// policy queues it), handed to the runner there, never pushed.
    fn clear(&self, recorded: Recorded, clearing: &Clearing) -> Result<Queued, FeedError> {
        let _ = (recorded, clearing);
        Err(FeedError::Io {
            ext_err_txt: FED_BY_THE_FEED.to_string(),
        })
    }
}

impl ChildControl for RunnerChild {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn interrupt(&self, cause: &Cause) -> Result<bool, ChildError> {
        let cause = cause.clone();
        self.streams.tell(&self.run, Down::Interrupt { cause })?;
        Ok(true)
    }

    /// The close is told and answered at once: the engine's exit is the
    /// runner's to record when it comes, so none is known here.
    fn end(&self, grace: Duration, cause: Option<&Cause>) -> Result<Ended, ChildError> {
        let cause = cause.cloned();
        self.streams.tell(&self.run, Down::Close { grace, cause })?;
        Ok(Ended {
            exit: Exit {
                code: None,
                signal: None,
            },
            undelivered: Vec::new(),
        })
    }
}

#[cfg(test)]
#[path = "runner_child.test.rs"]
mod tests;
