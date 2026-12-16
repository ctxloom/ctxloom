//! The session aggregate's snapshot: the folded state offered with every
//! answer and resumed from, whole, by a fresh instance; and the kernel
//! resuming a long stream from it instead of its first event.

use crate::domain::Session as _;
use angzarr_embedded::{SnapshotStore, StreamRef};

use crate::aggregate::tests::{mint, Session, HARP};
use crate::{AdoptRotations, BindEngineSession, RecordEnd, Rotation, SessionAggregate, SetKept};

fn at(seconds: i64) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp { seconds, nanos: 0 }
}

/// A session with a history: minted, bound, rotated, kept and ended.
fn lived() -> Session {
    let mut session = Session::new();
    session.run(mint(HARP)).unwrap();
    session
        .bound(BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: "/tmp/t.jsonl".to_string(),
            engine_version: Some("2.1.0".to_string()),
        })
        .unwrap();
    session
        .run(AdoptRotations {
            rotations: vec![Rotation {
                native_id: "older".to_string(),
                transcript_path: "/tmp/older.jsonl".to_string(),
                rotated_at: Some(at(50)),
            }],
        })
        .unwrap();
    session.run(SetKept { kept: true }).unwrap();
    session.run(RecordEnd { at: at(900) }).unwrap();
    session
}

/// A snapshot carries the whole folded session, so a fresh aggregate restored
/// from it equals the one the fold made.
#[test]
fn a_session_restored_from_its_snapshot_is_the_session_the_fold_made() {
    let session = lived();
    let folded = session.aggregate();
    assert!(
        folded.state().kept && !folded.state().rotations.is_empty(),
        "the history is in the state"
    );
    let anchor = folded
        .snapshot()
        .expect("a minted session offers a snapshot");
    let mut restored = SessionAggregate::default();
    restored.restore(anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}

/// A stream with no session offers no snapshot.
#[test]
fn a_session_not_yet_minted_offers_no_snapshot() {
    assert_eq!(SessionAggregate::default().snapshot(), None);
}

/// Why: the daemon crash-looped replaying a 24,616-event session stream on
/// every command. A command on a long stream must read only what the
/// snapshot does not cover.
#[test]
fn a_command_on_a_long_stream_loads_from_its_snapshot_not_from_its_first_event() {
    const TOGGLES: u32 = 40;
    let mut session = Session::minted();
    for n in 0..TOGGLES {
        session.run(SetKept { kept: n % 2 == 0 }).unwrap();
    }
    let events = session.pages().len() as u32;
    assert!(events > TOGGLES, "a stream of {events} events");
    let harness = session.harness();
    let stream = StreamRef::try_from(harness.cover()).unwrap();
    let stored = angzarr_embedded::testing::block_on_ready(harness.store().read_snapshot(stream))
        .unwrap()
        .expect("every write stores a snapshot");
    assert_eq!(
        stored
            .sequence
            .map(|sequence| sequence.sequence)
            .unwrap_or_default()
            + 1,
        u64::from(events),
        "at the stream's head"
    );

    let read_before = harness.store().unit_pages();
    session.run(SetKept { kept: false }).unwrap();
    let read = session.harness().store().unit_pages() - read_before;
    assert!(
        read < events / 4,
        "the command read {read} of {events} events: from its snapshot"
    );
}

/// The anchor as main wrote it: main's `SessionState` has `pending_messages`
/// (field 30) and no `sent_messages` (52) or `unhanded` (56), so the fields
/// this build added are absent, and the ids main sent and had not delivered
/// are in field 30 alone.
fn written_by_main(
    session: &Session,
    owner: Option<&str>,
    pending: &[&str],
) -> crate::domain::SessionState {
    let mut anchor = session.aggregate().snapshot().expect("a minted session");
    anchor.owner = owner.map(|session| crate::shared::SessionRef {
        session: session.to_string(),
        ..Default::default()
    });
    anchor.pending_messages = pending.iter().map(|id| (*id).to_string()).collect();
    anchor.sent_messages = Vec::new();
    anchor.unhanded = Vec::new();
    anchor
}

fn restored(anchor: crate::domain::SessionState) -> crate::SessionState {
    let mut aggregate = SessionAggregate::default();
    aggregate.restore(anchor).unwrap();
    aggregate.state().clone()
}

fn ids(unhanded: &[crate::UnhandedMessage]) -> Vec<&str> {
    unhanded.iter().map(|m| m.message_id.as_str()).collect()
}

/// A primary restored from a main snapshot holds its undelivered messages
/// only in field 30, which nothing but the hook read: they are seeded into
/// `unhanded` (a wake, from the user, in the order sent) and into
/// `sent_messages`, so the next run hands them once and a resend of one
/// records nothing.
#[test]
fn a_primary_restored_from_a_main_snapshot_is_handed_its_undelivered_messages() {
    let state = restored(written_by_main(&Session::minted(), None, &["m1", "m2"]));
    assert_eq!(ids(&state.unhanded), ["m1", "m2"]);
    assert!(state
        .unhanded
        .iter()
        .all(|m| m.delivery == crate::Delivery::Wake && m.sender.is_none()));
    assert_eq!(state.sent_messages, ["m1", "m2"]);
}

/// A child's undelivered messages on main were consumed on its run's stream,
/// which the session cannot see: feeding them again would break rule 6, so
/// nothing is seeded into `unhanded`. They are still messages it was sent.
#[test]
fn a_child_restored_from_a_main_snapshot_is_handed_nothing() {
    let state = restored(written_by_main(
        &Session::minted(),
        Some("owner-1"),
        &["m1"],
    ));
    assert!(state.unhanded.is_empty());
    assert_eq!(state.sent_messages, ["m1"]);
}

/// A snapshot this build wrote has every pending id in `sent_messages`, and
/// holds what it handed: it is restored as it is.
#[test]
fn a_snapshot_this_build_wrote_is_restored_as_it_is() {
    let mut anchor = written_by_main(&Session::minted(), None, &["m1", "m2"]);
    anchor.sent_messages = vec!["m1".to_string(), "m2".to_string()];
    anchor.unhanded = vec![crate::domain::UnhandedMessage {
        message_id: "m2".to_string(),
        delivery: crate::shared::Delivery::Steer,
        sender: None,
    }];
    let state = restored(anchor);
    assert_eq!(ids(&state.unhanded), ["m2"]);
    assert_eq!(state.unhanded[0].delivery, crate::Delivery::Steer);
}

/// The snapshot this build writes never fills field 30 (`pending_messages`): that field is read from an older build's snapshot alone, and a message sent is recorded in `sent_messages`.
#[test]
fn a_snapshot_this_build_writes_leaves_the_retired_pending_field_empty() {
    let mut session = Session::minted();
    session.given([crate::SessionEvent::MessageSent(crate::MessageSent {
        message_id: "m1".to_string(),
        delivery: crate::Delivery::Wake,
        text: "text".to_string(),
        sender: None,
        in_reply_to: None,
        run: 0,
        face: crate::Face::Driven,
        engine: String::new(),
        sender_turn: None,
        settled: false,
        requested: None,
    })]);
    let anchor = session.aggregate().snapshot().expect("a minted session");
    assert!(anchor.pending_messages.is_empty(), "{anchor:?}");
    assert_eq!(anchor.sent_messages, ["m1"]);
}
