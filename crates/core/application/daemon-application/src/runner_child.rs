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
    AgentFeed, ChildMessage, FeedError, MessageDelivery, Queued, Recorded, Unsent,
};
use run_ports::{
    ChildControl, ChildEngine, ChildError, ChildSpec, Ended, Exit, Launch, RunnerLauncher, Token,
};
use runs_application::Identity;

/// What the daemon tells a runner about its child.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// Give the engine `message` with `delivery`.
    Feed {
        message: ChildMessage,
        delivery: MessageDelivery,
    },
    /// Clear the engine's conversation.
    Clear,
    /// Cut the turn in flight.
    Interrupt,
    /// End the engine gracefully within `grace`.
    Close { grace: Duration },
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

impl AgentFeed for RunnerChild {
    /// The message is fed down the runner's streams and, to the daemon,
    /// HELD: not fed, and not sent again while held. The runner records it fed
    /// once it told the engine, and the engine's turn start says it too.
    fn send(
        &self,
        recorded: Recorded,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, Unsent> {
        match self
            .streams
            .tell(&self.run, Down::Feed { message, delivery })
        {
            Ok(()) => Ok(Queued::Held),
            Err(error) => Err(Unsent { error, recorded }),
        }
    }

    fn clear(&self, recorded: Recorded) -> Result<Queued, FeedError> {
        let _ = recorded;
        self.streams.tell(&self.run, Down::Clear)?;
        Ok(Queued::Written)
    }
}

impl ChildControl for RunnerChild {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn interrupt(&self) -> Result<bool, ChildError> {
        self.streams.tell(&self.run, Down::Interrupt)?;
        Ok(true)
    }

    /// The close is told and answered at once: the engine's exit is the
    /// runner's to record when it comes, so none is known here.
    fn end(&self, grace: Duration) -> Result<Ended, ChildError> {
        self.streams.tell(&self.run, Down::Close { grace })?;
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
