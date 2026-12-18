//! A handed titler launch's alarm: its id and instant, and what an id says of the attempt it
//! is for.

use angzarr_embedded::Timestamp;

use super::{
    title_handed_alarm, title_handed_at, title_handed_attempt, TITLE_HANDED_ALARM_PREFIX,
    TITLE_HANDED_SECONDS,
};
use crate::{owed_lease_alarm, title_retry_alarm};

const ROOT: [u8; 16] = [7; 16];

/// An alarm is named for its session, its retitle and its attempt, so the next attempt of the
/// same session arms another.
#[test]
fn the_alarm_names_its_session_its_retitle_and_its_attempt() {
    let first = title_handed_alarm(&ROOT, "", 1);
    assert!(first.starts_with(TITLE_HANDED_ALARM_PREFIX), "{first}");
    assert!(
        first.contains(&uuid::Uuid::from_bytes(ROOT).to_string()),
        "{first}"
    );
    assert_ne!(first, title_handed_alarm(&ROOT, "", 2));
    assert_ne!(first, title_handed_alarm(&ROOT, "again", 1));
    assert_ne!(first, title_handed_alarm(&[8; 16], "", 1));
}

/// The launch is counted lost its time after it was handed, nanoseconds kept.
#[test]
fn the_launch_is_lost_its_time_after_it_was_handed() {
    let handed = Timestamp {
        seconds: 1000,
        nanos: 5,
    };
    assert_eq!(
        title_handed_at(handed),
        Timestamp {
            seconds: 1000 + TITLE_HANDED_SECONDS,
            nanos: 5
        }
    );
}

/// The retitle and the attempt are read back from the id, a retitle holding colons whole; an
/// alarm of another kind, or an id that is malformed, is for none.
#[test]
fn the_attempt_is_read_back_from_the_alarm() {
    assert_eq!(
        title_handed_attempt(&title_handed_alarm(&ROOT, "", 3)),
        Some((String::new(), 3))
    );
    assert_eq!(
        title_handed_attempt(&title_handed_alarm(&ROOT, "a:b", 2)),
        Some(("a:b".to_string(), 2))
    );
    assert_eq!(title_handed_attempt(&title_retry_alarm(&ROOT, 3)), None);
    assert_eq!(title_handed_attempt(&owed_lease_alarm(&ROOT, 3)), None);
    let prefix = TITLE_HANDED_ALARM_PREFIX;
    assert_eq!(title_handed_attempt(&format!("{prefix}x:y:z")), None);
    assert_eq!(title_handed_attempt(&format!("{prefix}nothing")), None);
}
