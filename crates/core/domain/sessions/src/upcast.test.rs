//! A session stream recorded before the upgrade holds `MessageSent` events
//! whose delivery is the retired inform. Every reader of it is handed a
//! marked wake, and without the rule the same stream is refused.

use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{event_page, Cover, EventPage, Uuid};
use angzarr_embedded::{Any, Registry, Stream};

use super::{session_upcaster, INFORM_RECAST_NOTE};
use crate::{Delivery, MessageSent, SendMessage, SessionAggregate, SessionEvent, SESSION_DOMAIN};

fn cover() -> Cover {
    Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([7; 16])),
        edition: None,
    }
}

/// The registry of the domain as the daemon registers it.
fn registry() -> Registry {
    let mut registry = Registry::new();
    registry
        .aggregate_upcast::<SessionAggregate>(SessionAggregate::default, session_upcaster())
        .unwrap();
    registry
}

/// The registry before the rule: the aggregate with no upcaster.
fn registry_without_the_rule() -> Registry {
    let mut registry = Registry::new();
    registry
        .aggregate::<SessionAggregate>(SessionAggregate::default)
        .unwrap();
    registry
}

fn page(sequence: u64, event: &impl prost::Name) -> EventPage {
    let mut page = super::recorded_inform(sequence, "", "");
    page.body = Some(event_page::Body::Event(Any {
        type_url: event.type_url_of(),
        value: prost::Message::encode_to_vec(event),
    }));
    page
}

trait TypeUrlOf {
    fn type_url_of(&self) -> String;
}

impl<N: prost::Name> TypeUrlOf for N {
    fn type_url_of(&self) -> String {
        N::type_url()
    }
}

fn sent_in(stream: &Stream<SessionAggregate>) -> Vec<MessageSent> {
    stream
        .events()
        .iter()
        .filter_map(|envelope| match envelope.event() {
            SessionEvent::MessageSent(sent) => Some(sent.clone()),
            _ => None,
        })
        .collect()
}

// A stream recorded before the upgrade replays with the inform read as a
// wake whose text opens with the note: the aggregate's own load.
#[test]
fn an_old_inform_replays_as_a_wake_marked_as_one_once_an_inform() {
    let pages = [super::recorded_inform(0, "m1", "the tests pass")];
    let stream = Stream::<SessionAggregate>::replay(cover(), &pages, &registry()).unwrap();
    assert_eq!(
        sent_in(&stream),
        [MessageSent {
            message_id: "m1".to_string(),
            delivery: Delivery::Wake,
            text: format!("{INFORM_RECAST_NOTE}\nthe tests pass"),
            sender: None,
            in_reply_to: None,
        }]
    );
}

// The rule is what makes the stream readable: the same pages, no rule, are
// refused (the domain has no such delivery).
#[test]
fn without_the_rule_the_same_stream_is_refused() {
    let pages = [super::recorded_inform(0, "m1", "the tests pass")];
    let refused = Stream::<SessionAggregate>::replay(cover(), &pages, &registry_without_the_rule());
    assert!(refused.is_err(), "an inform is no delivery of this domain");
}

// A command's load of the stream goes through the rule too: the kernel
// replays the stored inform to decide the next message.
#[test]
fn a_command_loads_a_stream_holding_an_old_inform() {
    let mut harness: Harness<SessionAggregate> =
        Harness::new(registry(), cover()).with_samples(Samples::starting_at(100));
    harness
        .when(crate::aggregate::tests::mint(crate::aggregate::tests::HARP))
        .result()
        .unwrap();
    let head = harness.pages().len() as u64;
    plant(
        &harness,
        head,
        super::recorded_inform(head, "old", "from before"),
    );
    let sent = harness.when(SendMessage {
        message_id: "new".to_string(),
        delivery: Delivery::Wake,
        text: "after".to_string(),
        requester: None,
        in_reply_to: None,
        record_unwakeable: true,
    });
    assert!(sent.result().is_ok(), "the stream with an old inform loads");
}

// Everything but an inform is read as stored: a wake keeps its text, and an
// event of another type is the same bytes.
#[test]
fn a_wake_and_other_events_are_read_as_stored() {
    let wake = MessageSent {
        message_id: "m2".to_string(),
        delivery: Delivery::Wake,
        text: "now".to_string(),
        sender: None,
        in_reply_to: None,
    };
    let pages = [page(
        0,
        &sessions_proto::v1::MessageSent::from(wake.clone()),
    )];
    let stream = Stream::<SessionAggregate>::replay(cover(), &pages, &registry()).unwrap();
    assert_eq!(sent_in(&stream), [wake]);
}

fn plant(harness: &Harness<SessionAggregate>, head: u64, page: EventPage) {
    use angzarr_embedded::{EventStore, StreamRef, Write};
    let stream = StreamRef::try_from(harness.cover()).unwrap();
    angzarr_embedded::testing::block_on_ready(harness.store().inner().write(Write::append(
        stream,
        head,
        &[page],
    )))
    .unwrap();
}
