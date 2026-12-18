//! The owed incarnation's lease: its alarm's id and instant, and what an id
//! says of the incarnation it is for.

use angzarr_embedded::Timestamp;

use super::{
    owed_lease_alarm, owed_lease_at, owed_lease_incarnation, OWED_LEASE_ALARM_PREFIX,
    OWED_LEASE_SECONDS,
};
use crate::title_retry_alarm;

const ROOT: [u8; 16] = [7; 16];

/// An alarm is named for its session and its incarnation, so a session's
/// next incarnation arms another.
#[test]
fn the_alarm_names_its_session_and_its_incarnation() {
    let first = owed_lease_alarm(&ROOT, 1);
    assert!(first.starts_with(OWED_LEASE_ALARM_PREFIX), "{first}");
    assert!(
        first.contains(&uuid::Uuid::from_bytes(ROOT).to_string()),
        "{first}"
    );
    assert_ne!(first, owed_lease_alarm(&ROOT, 2));
    assert_ne!(first, owed_lease_alarm(&[8; 16], 1));
}

/// The lease lapses its length after the incarnation was owed, nanoseconds
/// kept.
#[test]
fn the_lease_lapses_its_length_after_the_incarnation_was_owed() {
    let owed = Timestamp {
        seconds: 1000,
        nanos: 5,
    };
    assert_eq!(
        owed_lease_at(owed),
        Timestamp {
            seconds: 1000 + OWED_LEASE_SECONDS,
            nanos: 5
        }
    );
}

/// The incarnation an alarm is for is read back from its id; an alarm of
/// another kind, or an id that is malformed, is for none.
#[test]
fn the_incarnation_is_read_back_from_the_alarm() {
    assert_eq!(owed_lease_incarnation(&owed_lease_alarm(&ROOT, 3)), Some(3));
    assert_eq!(owed_lease_incarnation(&title_retry_alarm(&ROOT, 3)), None);
    let prefix = OWED_LEASE_ALARM_PREFIX;
    assert_eq!(owed_lease_incarnation(&format!("{prefix}x:y")), None);
    assert_eq!(owed_lease_incarnation(&format!("{prefix}nothing")), None);
}
