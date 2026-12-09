//! The control of a child a runner hosts: each method a message down the
//! runner's streams, sent without waiting; a runner that is not attached, or
//! has not read what it was sent, takes nothing and the caller keeps its
//! right.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_feed_port::{
    AgentFeed, ChildMessage, FeedError, Gate, MessageDelivery, Queued, Recorded, Unsent,
};
use run_ports::{ChildControl, ChildError};

use super::{Down, RunnerChild, RunnerStreams};

const RUN: &str = "5f0c7a52-3333-5333-8333-000000000003";

/// The runner's streams as a test sets them: attached, detached or
/// backlogged, and what was told down them.
#[derive(Default)]
struct Streams {
    told: Mutex<Vec<(String, Down)>>,
    refusal: Mutex<Option<FeedError>>,
}

impl Streams {
    fn refusing(error: FeedError) -> Arc<Streams> {
        let streams = Streams::default();
        *streams.refusal.lock().unwrap() = Some(error);
        Arc::new(streams)
    }

    fn told(&self) -> Vec<(String, Down)> {
        self.told.lock().unwrap().clone()
    }
}

impl RunnerStreams for Streams {
    fn tell(&self, run: &str, down: Down) -> Result<(), FeedError> {
        if let Some(error) = self.refusal.lock().unwrap().clone() {
            return Err(error);
        }
        self.told.lock().unwrap().push((run.to_string(), down));
        Ok(())
    }
}

fn token() -> Recorded {
    Recorded::applied(Gate::TurnQueued, true).expect("a recorded turn")
}

fn child(streams: &Arc<Streams>) -> RunnerChild {
    RunnerChild::new(RUN, 4242, Arc::clone(streams) as Arc<dyn RunnerStreams>)
}

fn detached() -> FeedError {
    FeedError::RunnerDetached {
        run: RUN.to_string(),
    }
}

// A message sent is a Feed down the runner's streams. The runner, not the
// daemon, records it fed once it told the engine (one push down, one fact
// up): to the daemon it is held, neither fed nor to be sent again.
#[test]
fn a_message_is_fed_down_the_runners_streams_and_held() {
    let streams = Arc::new(Streams::default());
    let sent = child(&streams).send(
        token(),
        ChildMessage::new("m-1", "look at the build"),
        MessageDelivery::Steer,
    );
    assert_eq!(sent, Ok(Queued::Held));
    assert_eq!(
        streams.told(),
        [(
            RUN.to_string(),
            Down::Feed {
                message: ChildMessage::new("m-1", "look at the build"),
                delivery: MessageDelivery::Steer,
            }
        )]
    );
}

// The risk of a synchronous feed over an asynchronous link: a runner that is
// not attached, or has not read what it was sent, takes nothing. The send
// answers at once with why, and hands the token back so a later round's
// feed still holds the right.
#[test]
fn a_runner_that_cannot_take_it_hands_the_token_back() {
    let backlogged = FeedError::RunnerBacklogged {
        run: RUN.to_string(),
    };
    for error in [detached(), backlogged] {
        let streams = Streams::refusing(error.clone());
        let sent = child(&streams).send(
            token(),
            ChildMessage::new("m-1", "t"),
            MessageDelivery::Wake,
        );
        assert_eq!(
            sent,
            Err(Unsent {
                error: error.clone(),
                recorded: token(),
            })
        );
        assert!(streams.told().is_empty(), "{error:?}");
    }
}

// A clear is a Clear down the streams, taken now; a runner that is not
// attached takes none.
#[test]
fn a_clear_is_told_the_runner() {
    let streams = Arc::new(Streams::default());
    assert_eq!(child(&streams).clear(token()), Ok(Queued::Written));
    assert_eq!(streams.told(), [(RUN.to_string(), Down::Clear)]);
    let detached_streams = Streams::refusing(detached());
    assert_eq!(child(&detached_streams).clear(token()), Err(detached()));
}

// An interrupt is told the runner: asked, it is true; a runner that is not
// attached was not asked.
#[test]
fn an_interrupt_is_told_the_runner() {
    let streams = Arc::new(Streams::default());
    assert_eq!(child(&streams).interrupt(), Ok(true));
    assert_eq!(streams.told(), [(RUN.to_string(), Down::Interrupt)]);
    assert_eq!(
        child(&Streams::refusing(detached())).interrupt(),
        Err(ChildError::Feed(detached()))
    );
}

// An end is a Close down the streams with its grace, answered at once: the
// engine's exit is the runner's to record when it comes, so none is known
// here, and nothing is held back by the daemon.
#[test]
fn an_end_is_a_close_answered_without_waiting_for_the_exit() {
    let streams = Arc::new(Streams::default());
    let ended = child(&streams)
        .end(Duration::from_secs(5))
        .expect("an end told");
    assert_eq!((ended.exit.code, ended.exit.signal), (None, None));
    assert!(ended.undelivered.is_empty());
    assert_eq!(
        streams.told(),
        [(
            RUN.to_string(),
            Down::Close {
                grace: Duration::from_secs(5)
            }
        )]
    );
    assert_eq!(
        child(&Streams::refusing(detached())).end(Duration::from_secs(5)),
        Err(ChildError::Feed(detached()))
    );
}

// The pid is the one the runner's spawn gave.
#[test]
fn its_pid_is_the_runners() {
    assert_eq!(child(&Arc::new(Streams::default())).pid(), 4242);
}
