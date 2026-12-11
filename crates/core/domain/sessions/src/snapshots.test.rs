//! The session aggregate's snapshot: the folded state offered with every
//! answer and resumed from, whole, by a fresh instance; and the kernel
//! resuming a long stream from it instead of its first event.

use angzarr_embedded::markup::Snapshots;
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
        stored.sequence + 1,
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
