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
use run_ports::{ChildControl, ChildError, Ended, Exit};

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
