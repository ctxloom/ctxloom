//! The runner service's Turn stream (design 3.3): a turn's feeds announced
//! down the control stream with `TurnReady`, served when the runner opens the
//! turn, and what the runner's engine would not take given back to the
//! daemon. Driven over a real listener, as a runner dials it.

use std::sync::Arc;

use daemon_proto::ctxloom::r#type::v1::Delivery;
use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::{
    attach_response, turn_request, turn_response, Cause, Feed, Open, Refused, Took, TurnRef,
    TurnRequest, TurnResponse,
};
use run_ports::{Bearer, Token};
use tokio::sync::mpsc;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::Code;

use crate::runner::tests::{
    attach_key, bootstrap, daemon_over, dial, hello, store, with_key, Daemon, Stream, RUN, SESSION,
};
use crate::runner::{Registry, Unsent};

const TURN: &str = "4";

fn feed(id: &str) -> Feed {
    Feed {
        sequence: 4,
        message_id: id.to_string(),
        text: format!("text of {id}"),
        delivery: Delivery::Wake.into(),
        cause: Some(Cause {
            stream: format!("runs/{RUN}"),
            sequence: 4,
        }),
    }
}

fn turn_of(run: &str) -> TurnRef {
    TurnRef {
        run: run.to_string(),
        turn: TURN.to_string(),
    }
}

fn open(run: &str) -> TurnRequest {
    TurnRequest {
        kind: Some(turn_request::Kind::Open(Open {
            turn: Some(turn_of(run)),
        })),
    }
}

/// A runner's side of one Turn stream.
struct Turn {
    up: mpsc::Sender<TurnRequest>,
    down: tonic::Streaming<TurnResponse>,
}

async fn dial_turn(
    daemon: &Daemon,
    bearer: &Bearer,
    first: TurnRequest,
) -> Result<Turn, tonic::Status> {
    let (up, receiver) = mpsc::channel(8);
    up.send(first).await.unwrap();
    let down = RunnerServiceClient::new(daemon.channel.clone())
        .turn(with_key(ReceiverStream::new(receiver), bearer))
        .await?
        .into_inner();
    Ok(Turn { up, down })
}

/// The runner, attached and welcomed.
async fn attached(daemon: &Daemon) -> Stream {
    let mut runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    runner.down.message().await.unwrap().unwrap(); // Welcome
    runner
}

/// The next feed down the Turn stream, by id.
async fn next_fed(turn: &mut Turn) -> String {
    match turn.down.message().await.unwrap().unwrap().kind {
        Some(turn_response::Kind::Feed(feed)) => feed.message_id,
        other => panic!("a feed, not {other:?}"),
    }
}

/// What `registry` gave back for `RUN`, once it holds `count` ids.
async fn given_back(registry: &Registry, count: usize) -> Vec<String> {
    let mut back = Vec::new();
    loop {
        let changed = registry.given_back.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        back.extend(registry.refused(RUN));
        if back.len() >= count {
            return back;
        }
        changed.await;
    }
}

/// A turn's first feed is announced down the control stream; the runner dials the turn and is
/// served it, and a later feed of the same turn goes straight down the open Turn stream, announced
/// no second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_turns_feeds_are_announced_once_and_served_when_the_runner_opens_it() {
    let daemon = daemon_over(&store()).await;
    let mut runner = attached(&daemon).await;
    assert_eq!(daemon.registry.feed(RUN, TURN, feed("m1")), Ok(()));
    let ready = runner.down.message().await.unwrap().unwrap();
    assert!(matches!(
        ready.kind,
        Some(attach_response::Kind::TurnReady(ref ready)) if ready.turn == Some(turn_of(RUN))
    ));
    let mut turn = dial_turn(&daemon, &attach_key(), open(RUN)).await.unwrap();
    assert_eq!(next_fed(&mut turn).await, "m1");
    assert_eq!(daemon.registry.feed(RUN, TURN, feed("m2")), Ok(()));
    assert_eq!(next_fed(&mut turn).await, "m2");
    let leaving = attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default());
    assert_eq!(
        daemon.registry.send(RUN, leaving),
        Ok(3),
        "one TurnReady (2) before it"
    );
}

/// What the engine would not take is given back for the daemon to send again, and so is a feed the
/// stream ended without an answer for (a resend the engine already took answers Already); what it
/// took is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_refused_feed_and_one_unanswered_when_the_stream_ends_are_given_back() {
    let daemon = daemon_over(&store()).await;
    let _runner = attached(&daemon).await;
    for id in ["m1", "m2", "m3"] {
        daemon.registry.feed(RUN, TURN, feed(id)).unwrap();
    }
    let mut turn = dial_turn(&daemon, &attach_key(), open(RUN)).await.unwrap();
    for _ in 0..3 {
        next_fed(&mut turn).await;
    }
    let answer = |kind| TurnRequest { kind: Some(kind) };
    turn.up
        .send(answer(turn_request::Kind::Took(Took {
            message_id: "m1".to_string(),
            ..Took::default()
        })))
        .await
        .unwrap();
    turn.up
        .send(answer(turn_request::Kind::Refused(Refused {
            message_id: "m2".to_string(),
            why: "closed".to_string(),
        })))
        .await
        .unwrap();
    assert_eq!(given_back(&daemon.registry, 1).await, ["m2"]);
    drop(turn);
    assert_eq!(given_back(&daemon.registry, 1).await, ["m3"]);
}

/// A feed waiting for its runner to open the turn is given back, once, when the runner detaches
/// first, so nothing the daemon handed is lost.
#[test]
fn a_waiting_feed_whose_runner_detaches_is_given_back() {
    let registry = Arc::new(Registry::default());
    let (attachment, _down) = registry.attach(RUN);
    registry.feed(RUN, TURN, feed("m1")).unwrap();
    assert!(registry.refused(RUN).is_empty());
    drop(attachment);
    assert_eq!(registry.refused(RUN), ["m1"]);
    assert!(registry.refused(RUN).is_empty(), "given back once");
}

/// A feed for a run with no runner attached is refused as not attached and nothing is held for it.
#[test]
fn a_feed_for_a_run_with_no_runner_attached_is_refused_by_code() {
    let registry = Registry::default();
    let refused = registry.feed(RUN, TURN, feed("m1")).unwrap_err();
    assert!(matches!(refused, Unsent::NotAttached(_)));
    assert!(registry.refused(RUN).is_empty());
}

/// The daemon never waits on a runner that does not open its turn: past the backlog a feed is
/// refused and the daemon keeps it.
#[test]
fn a_turn_its_runner_does_not_open_is_refused_past_its_backlog() {
    let registry = Arc::new(Registry::default());
    let (_attachment, _down) = registry.attach(RUN);
    for at in 0..crate::runner::TURN_BACKLOG {
        registry.feed(RUN, TURN, feed(&format!("m{at}"))).unwrap();
    }
    let refused = registry.feed(RUN, TURN, feed("over")).unwrap_err();
    assert!(matches!(refused, Unsent::Backlogged(_)));
}

/// A Turn stream whose first message is not Open is refused as an invalid argument under its own
/// open-missing code.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_turn_stream_that_does_not_begin_with_open_is_refused_by_code() {
    let daemon = daemon_over(&store()).await;
    let took = TurnRequest {
        kind: Some(turn_request::Kind::Took(Took::default())),
    };
    let refused = dial_turn(&daemon, &attach_key(), took).await.err().unwrap();
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(refused.message(), "daemon-api-runner-open-missing");
}

/// A Turn stream is the attach key's alone: the key opens its own run's turns only, and another
/// run's turn, the bootstrap token (which only the control stream exchanges) and another key each
/// open none.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_turn_is_opened_with_its_own_runs_attach_key_only() {
    let daemon = daemon_over(&store()).await;
    let _runner = attached(&daemon).await;
    let other = "5f0c7a52-1111-5111-8111-000000000009";
    let cases = [
        ("another run's turn", attach_key(), open(other)),
        (
            "the bootstrap token",
            Bearer::compose(RUN, &bootstrap()),
            open(RUN),
        ),
        (
            "another key",
            Bearer::compose(RUN, &Token::from_bytes([1; 32])),
            open(RUN),
        ),
    ];
    for (what, bearer, first) in cases {
        let refused = dial_turn(&daemon, &bearer, first).await.err();
        assert_eq!(
            refused.map(|s| s.code()),
            Some(Code::Unauthenticated),
            "{what}"
        );
    }
}

/// The turns `registry` holds, by run and turn.
fn held(registry: &Registry) -> Vec<(String, String)> {
    let table = registry.table.lock().unwrap();
    table.turns.open.keys().cloned().collect()
}

fn key(run: &str, turn: &str) -> (String, String) {
    (run.to_string(), turn.to_string())
}

/// A turn with nothing waiting, nothing unanswered and no open stream is not held, whether its
/// stream ended, its runner detached or its announcement could not be sent, so the registry holds
/// only what still has a use.
#[test]
fn a_turn_left_with_nothing_is_not_held() {
    let registry = Arc::new(Registry::default());
    let (attachment, _down) = registry.attach(RUN);
    let (epoch, _turn) = registry.opened(RUN, TURN);
    super::ended(
        &mut registry.table.lock().unwrap(),
        RUN,
        &key(RUN, TURN),
        epoch,
    );
    assert!(held(&registry).is_empty(), "its stream ended");
    registry.feed(RUN, TURN, feed("m1")).unwrap();
    drop(attachment);
    assert!(held(&registry).is_empty(), "its runner detached");
    let (_attachment, down) = registry.attach(RUN);
    drop(down);
    let refused = registry.feed(RUN, TURN, feed("m2")).unwrap_err();
    assert!(matches!(refused, Unsent::NotAttached(_)));
    assert!(held(&registry).is_empty(), "its announcement was not sent");
    assert_eq!(
        registry.refused(RUN),
        ["m1"],
        "the unsent one the daemon kept"
    );
}

/// A turn's stream ending, or another run's runner detaching, leaves every other turn that still
/// has a use as it was: one with feeds waiting for its runner to open it, and one open whose next
/// feed goes straight down.
#[test]
fn a_turn_ending_or_another_runner_detaching_leaves_the_other_turns_held() {
    let other = "5f0c7a52-1111-5111-8111-000000000009";
    let registry = Arc::new(Registry::default());
    let (_attachment, _down) = registry.attach(RUN);
    let (detaching, _other_down) = registry.attach(other);
    let (_, mut open) = registry.opened(RUN, TURN);
    registry.feed(RUN, "5", feed("waiting")).unwrap();
    let (ending, _ended) = registry.opened(RUN, "6");
    registry.feed(other, TURN, feed("theirs")).unwrap();
    super::ended(
        &mut registry.table.lock().unwrap(),
        RUN,
        &key(RUN, "6"),
        ending,
    );
    drop(detaching);
    assert_eq!(held(&registry), [key(RUN, TURN), key(RUN, "5")]);
    registry.feed(RUN, TURN, feed("m1")).unwrap();
    match open.try_recv().map(|response| response.kind) {
        Ok(Some(turn_response::Kind::Feed(fed))) => assert_eq!(fed.message_id, "m1"),
        other => panic!("m1 down the open turn, not {other:?}"),
    }
}

// The run feed's service: a terminal run's client is told what its run owes
// it after its resume point, fed the turns it opens, and what it took is
// recorded fed.

mod feeding {
    use std::sync::Mutex;

    use angzarr_coordinator::angzarr_ports::BoxFuture;
    use angzarr_coordinator::Credential;
    use daemon_api::{Due, MessageTexts, RunOwed};
    use daemon_proto::runner::{
        Accepted, Closing, Queued, RecordRequest, RecordResponse, SendRequest, SendResponse,
        WriteDelivery,
    };

    use super::*;
    use crate::runner::tests::{daemon_serving, hello_after, turn_due, Owes, Texts};
    use crate::RunnerWrites;

    /// The facts recorded, in order, as the store would have them.
    #[derive(Default)]
    struct Recorded {
        facts: Mutex<Vec<RecordRequest>>,
        wrote: tokio::sync::Notify,
    }

    impl Recorded {
        async fn until(&self, count: usize) -> Vec<RecordRequest> {
            loop {
                let wrote = self.wrote.notified();
                tokio::pin!(wrote);
                wrote.as_mut().enable();
                let facts = self.facts.lock().unwrap().clone();
                if facts.len() >= count {
                    return facts;
                }
                wrote.await;
            }
        }
    }

    impl RunnerWrites for Recorded {
        fn record<'a>(
            &'a self,
            _: &'a Credential,
            request: RecordRequest,
        ) -> BoxFuture<'a, Result<RecordResponse, tonic::Status>> {
            Box::pin(async move {
                self.facts.lock().unwrap().push(request);
                self.wrote.notify_waiters();
                Ok(RecordResponse {
                    accepted: Some(Accepted {
                        delivery: WriteDelivery::Applied.into(),
                    }),
                })
            })
        }

        fn send<'a>(
            &'a self,
            _: &'a Credential,
            _: SendRequest,
        ) -> BoxFuture<'a, Result<SendResponse, tonic::Status>> {
            Box::pin(async { Err(tonic::Status::unimplemented("no sends")) })
        }
    }

    struct World {
        daemon: Daemon,
        owes: Arc<Owes>,
        recorded: Arc<Recorded>,
    }

    async fn world(dues: Vec<Due>) -> World {
        let owes = Arc::new(Owes::default());
        owes.set(RUN, dues);
        let recorded = Arc::new(Recorded::default());
        let daemon = daemon_serving(
            &store(),
            Arc::clone(&recorded) as Arc<dyn RunnerWrites>,
            Some((
                Arc::clone(&owes) as Arc<dyn RunOwed>,
                Arc::new(Texts) as Arc<dyn MessageTexts>,
            )),
        )
        .await;
        World {
            daemon,
            owes,
            recorded,
        }
    }

    /// Attach with `resume_after`, past the Welcome.
    async fn attach_after(world: &World, resume_after: u64) -> Stream {
        let mut runner = dial(
            &world.daemon.channel,
            &attach_key(),
            hello_after(SESSION, resume_after),
        )
        .await
        .unwrap();
        runner.down.message().await.unwrap().unwrap(); // Welcome
        runner
    }

    /// The next control message down, which must be a TurnReady, as the turn it names.
    async fn next_ready(runner: &mut Stream) -> String {
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::TurnReady(ready)) => ready.turn.unwrap().turn,
            other => panic!("a TurnReady, not {other:?}"),
        }
    }

    fn took(id: &str) -> TurnRequest {
        TurnRequest {
            kind: Some(turn_request::Kind::Took(Took {
                message_id: id.to_string(),
                queued: Queued::Written.into(),
            })),
        }
    }

    fn open_turn(turn: &str) -> TurnRequest {
        TurnRequest {
            kind: Some(turn_request::Kind::Open(Open {
                turn: Some(TurnRef {
                    run: RUN.to_string(),
                    turn: turn.to_string(),
                }),
            })),
        }
    }

    /// A client attaching with resume_after 0 is told every turn its run owes, oldest first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_attaching_with_resume_after_zero_is_told_every_owed_turn() {
        let world = world(vec![turn_due(3, &["a"]), turn_due(5, &["b"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        assert_eq!(next_ready(&mut runner).await, "5");
    }

    /// A turn at sequence 0 (queued before the run's enqueue) is told once: a later move of the
    /// feed tells only what is new, not the turn again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_at_sequence_zero_is_told_once() {
        let world = world(vec![turn_due(0, &["a"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "0");
        world
            .owes
            .set(RUN, vec![turn_due(0, &["a"]), turn_due(4, &["b"])]);
        assert_eq!(next_ready(&mut runner).await, "4");
    }

    /// A client attaching at sequence s is told only what comes after s.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_attaching_at_a_sequence_is_told_only_what_comes_after() {
        let world = world(vec![turn_due(3, &["a"]), turn_due(5, &["b"])]).await;
        let mut runner = attach_after(&world, 3).await;
        assert_eq!(next_ready(&mut runner).await, "5");
        let leaving = attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default());
        assert_eq!(
            world.daemon.registry.send(RUN, leaving),
            Ok(3),
            "Welcome (1) and one TurnReady (2) only"
        );
    }

    /// A turn the run comes to owe while the client is attached is told it when the feed moves,
    /// and a turn already told is not told again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_queued_while_attached_is_told_when_the_feed_moves() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        world
            .owes
            .set(RUN, vec![turn_due(3, &["a"]), turn_due(7, &["c"])]);
        assert_eq!(next_ready(&mut runner).await, "7");
    }

    /// A stop owed is told as a Close citing its sequence, and the run's end as a dismissal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_stop_is_told_as_a_close_and_the_end_as_a_dismissal() {
        let world = world(vec![Due::Stop { sequence: 4 }, Due::End { sequence: 6 }]).await;
        let mut runner = attach_after(&world, 0).await;
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::Close(close)) => {
                assert_eq!(close.cause.unwrap().sequence, 4);
            }
            other => panic!("a Close, not {other:?}"),
        }
        assert!(matches!(
            runner.down.message().await.unwrap().unwrap().kind,
            Some(attach_response::Kind::Dismiss(ref dismiss))
                if dismiss.why == i32::from(daemon_proto::runner::DismissReason::Closed)
        ));
    }

    /// A run the feed does not know as terminal is told nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_run_the_feed_does_not_serve_is_told_nothing() {
        let world = world(vec![]).await;
        world.owes.state.lock().unwrap().1.remove(RUN);
        let _runner = attach_after(&world, 0).await;
        let leaving = attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default());
        assert_eq!(world.daemon.registry.send(RUN, leaving), Ok(2));
    }

    /// An opened turn is fed message by message with its sequence, each as the run's own text, and
    /// what the client took is recorded fed once, keyed by the run, sequence and messages.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_opened_is_fed_and_what_was_taken_is_recorded_fed() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        for id in ["a", "b"] {
            match turn.down.message().await.unwrap().unwrap().kind {
                Some(turn_response::Kind::Feed(feed)) => {
                    assert_eq!(feed.message_id, id);
                    assert_eq!(feed.text, format!("text of {id}"));
                    assert_eq!(feed.sequence, 3);
                    assert_eq!(feed.cause.unwrap().sequence, 3);
                }
                other => panic!("a feed, not {other:?}"),
            }
            turn.up.send(took(id)).await.unwrap();
        }
        let facts = world.recorded.until(1).await;
        let ids = ["a".to_string(), "b".to_string()];
        assert_eq!(facts[0].fact_id, runs::turn_fed_key(RUN, 3, &ids));
        assert_eq!(
            facts[0].stream,
            i32::from(daemon_proto::runner::OwnStream::Run)
        );
        assert!(facts[0]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordTurnFed"));
        assert!(
            turn.down.message().await.unwrap().is_none(),
            "the turn's stream ends"
        );
        assert_eq!(world.recorded.facts.lock().unwrap().len(), 1);
    }

    /// A turn the feed no longer owes (fed already) is served an empty stream and records nothing;
    /// a message whose text is unknown is not fed and not recorded fed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn an_unowed_turn_is_empty_and_an_unknown_message_is_not_fed() {
        let world = world(vec![turn_due(3, &["unknown", "a"])]).await;
        let mut gone = dial_turn(&world.daemon, &attach_key(), open_turn("9"))
            .await
            .unwrap();
        assert!(gone.down.message().await.unwrap().is_none());
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        let facts = world.recorded.until(1).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
    }

    /// A client that closes its stream with a message unanswered has the answered ones recorded
    /// fed, as a range of their own; the rest stays owed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_stream_closed_early_records_the_answered_prefix() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Closing(Closing::default())),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(1).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
    }

    /// A message the engine refuses is recorded refused, as a range of its own keyed by the run,
    /// the sequence and the refused messages, beside the fed record of what it took.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_refused_message_is_recorded_refused_beside_what_was_taken() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        assert_eq!(next_fed(&mut turn).await, "b");
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Refused(Refused {
                    message_id: "b".to_string(),
                    ..Refused::default()
                })),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(2).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
        assert_eq!(
            facts[1].fact_id,
            runs::feed_refused_key(RUN, 3, &["b".to_string()])
        );
        assert!(facts[1]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordFeedRefused"));
    }

    /// The gate refuses a client without the run's credential on the feed's Turn stream, and on
    /// its Attach, and feeds it nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_without_the_runs_credential_is_refused() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let other = Bearer::compose(RUN, &Token::from_bytes([1; 32]));
        let refused = dial_turn(&world.daemon, &other, open_turn("3")).await.err();
        assert_eq!(refused.map(|s| s.code()), Some(Code::Unauthenticated));
        let refused = dial(&world.daemon.channel, &other, hello_after(SESSION, 0))
            .await
            .err();
        assert_eq!(refused.map(|s| s.code()), Some(Code::Unauthenticated));
        assert!(world.recorded.facts.lock().unwrap().is_empty());
    }
}
