//! The daemon's runner streams over the serving adapter's registry: each
//! `Down` as the runner protocol's message, citing its cause, and the
//! registry's refusals as the feed's.

use std::sync::Arc;
use std::time::Duration;

use agent_feed_port::{Cause, ChildMessage, Clearing, FeedError, MessageDelivery};
use daemon_api_grpc::{Attachment, Registry};
use daemon_application::{Down, RunnerStreams};
use daemon_proto::ctxloom::r#type::v1::Delivery;
use daemon_proto::google::protobuf::Duration as WireDuration;
use daemon_proto::runner::{
    self as v1, attach_response, AttachResponse, Clear, Close, Stop, StopMode,
};
use tokio::sync::mpsc;

use super::{feed_of, RegistryStreams};

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";

fn page(sequence: u64) -> Cause {
    Cause::on("runs", RUN, sequence)
}

fn wire(cause: &Cause) -> Option<v1::Cause> {
    Some(v1::Cause {
        stream: cause.stream.clone(),
        sequence: cause.sequence,
    })
}

/// The daemon's streams over a registry the run's runner is attached to, and
/// what comes down its control stream.
fn attached() -> (
    RegistryStreams,
    Arc<Registry>,
    Attachment,
    mpsc::Receiver<AttachResponse>,
) {
    let registry = Arc::new(Registry::default());
    let (attachment, down) = registry.attach(RUN);
    (
        RegistryStreams::new(Arc::clone(&registry)),
        registry,
        attachment,
        down,
    )
}

fn next(down: &mut mpsc::Receiver<AttachResponse>) -> attach_response::Kind {
    down.try_recv()
        .expect("a control message")
        .kind
        .expect("a kind")
}

/// A clear goes down the runner's control stream carrying its clear id and its cause.
#[test]
fn a_clear_goes_down_the_control_stream_with_its_id_and_cause() {
    let (streams, _registry, _attachment, mut down) = attached();
    let clearing = Clearing {
        clear_id: "c1".to_string(),
        cause: page(7),
    };
    streams.tell(RUN, Down::Clear { clearing }).unwrap();
    assert_eq!(
        next(&mut down),
        attach_response::Kind::Clear(Clear {
            clear_id: "c1".to_string(),
            cause: wire(&page(7)),
        })
    );
}

/// An interrupt cites its cause, which the Turn stream's `Interrupt` cannot carry, so it goes down the control stream as an interrupting stop.
#[test]
fn an_interrupt_is_a_stop_that_interrupts_citing_its_cause() {
    let (streams, _registry, _attachment, mut down) = attached();
    streams
        .tell(RUN, Down::Interrupt { cause: page(9) })
        .unwrap();
    assert_eq!(
        next(&mut down),
        attach_response::Kind::Stop(Stop {
            cause: wire(&page(9)),
            mode: StopMode::Interrupt.into(),
        })
    );
}

/// A close carries its grace period and cites what asked it; the daemon's own drain or exit cites nothing.
#[test]
fn a_close_carries_its_grace_and_its_cause_or_none() {
    let (streams, _registry, _attachment, mut down) = attached();
    let grace = Duration::from_millis(1500);
    streams
        .tell(
            RUN,
            Down::Close {
                grace,
                cause: Some(page(11)),
            },
        )
        .unwrap();
    streams
        .tell(RUN, Down::Close { grace, cause: None })
        .unwrap();
    let wire_grace = Some(WireDuration {
        seconds: 1,
        nanos: 500_000_000,
    });
    assert_eq!(
        next(&mut down),
        attach_response::Kind::Close(Close {
            cause: wire(&page(11)),
            grace: wire_grace,
        })
    );
    assert_eq!(
        next(&mut down),
        attach_response::Kind::Close(Close {
            cause: None,
            grace: wire_grace,
        })
    );
}

/// A feed is announced once per turn its cause names, a steer joining an announced turn adds no second announcement, and feeds nobody opened the turn for are given back as refused when the runner detaches.
#[test]
fn a_feed_is_announced_for_the_turn_its_cause_names_and_given_back_unopened() {
    let (streams, _registry, attachment, mut down) = attached();
    streams
        .tell(
            RUN,
            Down::Feed {
                cause: page(4),
                turn: 4,
                message: ChildMessage::new("m1", "text of m1"),
                delivery: MessageDelivery::Wake,
            },
        )
        .unwrap();
    let attach_response::Kind::TurnReady(ready) = next(&mut down) else {
        panic!("a TurnReady")
    };
    let turn = ready.turn.expect("a turn");
    assert_eq!((turn.run.as_str(), turn.turn.as_str()), (RUN, "4"));
    // A steer joined to turn 4 by page 6 goes down turn 4's stream, which
    // is announced already: no second TurnReady.
    streams
        .tell(
            RUN,
            Down::Feed {
                cause: page(6),
                turn: 4,
                message: ChildMessage::new("m2", "text of m2"),
                delivery: MessageDelivery::Steer,
            },
        )
        .unwrap();
    assert!(down.try_recv().is_err(), "one turn, one TurnReady");
    assert!(streams.refused(RUN).is_empty());
    drop(attachment);
    assert_eq!(streams.refused(RUN), ["m1", "m2"]);
}

/// A feed on the wire carries its message id and text, its delivery kind and its cause.
#[test]
fn a_feed_carries_its_message_its_delivery_and_its_cause() {
    for (delivery, wired) in [
        (MessageDelivery::Wake, Delivery::Wake),
        (MessageDelivery::Steer, Delivery::Steer),
        (MessageDelivery::Urgent, Delivery::Urgent),
        (MessageDelivery::Interrupt, Delivery::Interrupt),
    ] {
        let feed = feed_of(&page(4), ChildMessage::new("m1", "text of m1"), delivery);
        assert_eq!(
            feed,
            v1::Feed {
                message_id: "m1".to_string(),
                text: "text of m1".to_string(),
                delivery: wired.into(),
                cause: wire(&page(4)),
                sequence: 4,
            }
        );
    }
}

/// The daemon never waits on a runner: one not attached is refused as detached and one not reading as backlogged, each naming the run.
#[test]
fn a_runner_not_attached_or_not_reading_is_refused_with_why() {
    let registry = Arc::new(Registry::default());
    let streams = RegistryStreams::new(Arc::clone(&registry));
    let interrupt = || Down::Interrupt { cause: page(1) };
    assert_eq!(
        streams.tell(RUN, interrupt()),
        Err(FeedError::RunnerDetached {
            run: RUN.to_string()
        })
    );
    let (_attachment, _down) = registry.attach(RUN);
    let refused = std::iter::repeat_with(|| streams.tell(RUN, interrupt()))
        .find(Result::is_err)
        .expect("a backlog");
    assert_eq!(
        refused,
        Err(FeedError::RunnerBacklogged {
            run: RUN.to_string()
        })
    );
}
