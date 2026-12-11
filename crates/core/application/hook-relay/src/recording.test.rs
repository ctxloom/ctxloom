use super::{NotRecorded, Unrecorded};

/// An observation that is neither recorded nor held is the dropped kind.
#[test]
fn test_a_not_recorded_observation_converts_to_a_dropped_one() {
    let not = NotRecorded {
        what: "fact-1".to_string(),
        why: "unavailable".to_string(),
    };
    assert_eq!(Unrecorded::from(not.clone()), Unrecorded::Dropped(not));
}
