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
