//! The control of a child a runner hosts: each method a message down the
//! runner's streams, sent without waiting; a runner that is not attached, or
//! has not read what it was sent, takes nothing and the caller keeps its
//! right.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_feed_port::{
    AgentFeed, Cause, ChildMessage, Clearing, FeedError, Gate, MessageDelivery, Queued, Queueing,
    Recorded, Unsent,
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

    fn refused(&self, _run: &str) -> Vec<String> {
        Vec::new()
    }
}

fn token() -> Recorded {
    Recorded::applied(Gate::TurnQueued, true).expect("a recorded turn")
}

fn child(streams: &Arc<Streams>) -> RunnerChild {
    RunnerChild::new(RUN, 4242, Arc::clone(streams) as Arc<dyn RunnerStreams>)
}

/// The page that recorded what is told: a turn's queueing, a clear, a stop.
fn page(sequence: u64) -> Cause {
    Cause::on("runs", RUN, sequence)
}

/// A turn queued by the page at `sequence`, its messages into that turn.
fn queued(sequence: u64) -> Queueing {
    Queueing {
        cause: page(sequence),
        turn: sequence,
    }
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
        &queued(4),
        ChildMessage::new("m-1", "look at the build"),
        MessageDelivery::Steer,
    );
    assert_eq!(sent, Ok(Queued::Held));
    assert_eq!(
        streams.told(),
        [(
            RUN.to_string(),
            Down::Feed {
                cause: page(4),
                turn: 4,
                message: ChildMessage::new("m-1", "look at the build"),
                delivery: MessageDelivery::Steer,
            }
        )]
    );
}

// A steer joined to the turn in flight cites the page that joined it and
// goes into the turn it joined.
#[test]
fn a_joined_steer_is_fed_into_the_turn_it_joined() {
    let streams = Arc::new(Streams::default());
    let joined = Queueing {
        cause: page(6),
        turn: 4,
    };
    let _ = child(&streams).send(
        token(),
        &joined,
        ChildMessage::new("m-2", "also this"),
        MessageDelivery::Steer,
    );
    assert!(matches!(
        &streams.told()[0].1,
        Down::Feed { cause, turn: 4, .. } if *cause == page(6)
    ));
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
            &queued(4),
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

// A clear is a Clear down the streams, naming its id and the page that
// handed it, taken now; a runner that is not attached takes none.
#[test]
fn a_clear_is_told_the_runner_with_its_id_and_page() {
    let clearing = Clearing {
        clear_id: "c-1".to_string(),
        cause: Cause::on("sessions", "s", 9),
    };
    let streams = Arc::new(Streams::default());
    assert_eq!(
        child(&streams).clear(token(), &clearing),
        Ok(Queued::Written)
    );
    assert_eq!(
        streams.told(),
        [(
            RUN.to_string(),
            Down::Clear {
                clearing: clearing.clone()
            }
        )]
    );
    let detached_streams = Streams::refusing(detached());
    assert_eq!(
        child(&detached_streams).clear(token(), &clearing),
        Err(detached())
    );
}

// An interrupt is told the runner citing the stop that asked it: asked, it
// is true; a runner that is not attached was not asked.
#[test]
fn an_interrupt_is_told_the_runner() {
    let streams = Arc::new(Streams::default());
    assert_eq!(child(&streams).interrupt(&page(7)), Ok(true));
    assert_eq!(
        streams.told(),
        [(RUN.to_string(), Down::Interrupt { cause: page(7) })]
    );
    assert_eq!(
        child(&Streams::refusing(detached())).interrupt(&page(7)),
        Err(ChildError::Feed(detached()))
    );
}

// An end is a Close down the streams with its grace and the page that asked
// it (none when nothing recorded did), answered at once: the engine's exit
// is the runner's to record when it comes, so none is known here.
#[test]
fn an_end_is_a_close_answered_without_waiting_for_the_exit() {
    let streams = Arc::new(Streams::default());
    let ended = child(&streams)
        .end(Duration::from_secs(5), Some(&page(7)))
        .expect("an end told");
    assert_eq!((ended.exit.code, ended.exit.signal), (None, None));
    assert!(ended.undelivered.is_empty());
    child(&streams)
        .end(Duration::from_secs(1), None)
        .expect("an end told");
    assert_eq!(
        streams.told(),
        [
            (
                RUN.to_string(),
                Down::Close {
                    grace: Duration::from_secs(5),
                    cause: Some(page(7)),
                }
            ),
            (
                RUN.to_string(),
                Down::Close {
                    grace: Duration::from_secs(1),
                    cause: None,
                }
            )
        ]
    );
    assert_eq!(
        child(&Streams::refusing(detached())).end(Duration::from_secs(5), None),
        Err(ChildError::Feed(detached()))
    );
}

// The pid is the one the runner's spawn gave.
#[test]
fn its_pid_is_the_runners() {
    assert_eq!(child(&Arc::new(Streams::default())).pid(), 4242);
}
