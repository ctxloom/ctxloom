use std::time::{Duration, UNIX_EPOCH};

use super::utc;

/// The time is told as the calendar says it: the epoch, a leap day, the end of a century that is no leap year, and the
/// shared test clock's start.
#[test]
fn the_time_is_told_as_the_calendar_says() {
    let at = |secs: u64| utc(UNIX_EPOCH + Duration::from_secs(secs));
    assert_eq!(at(0), "1970-01-01 00:00:00 UTC");
    assert_eq!(at(951_782_400 + 3_661), "2000-02-29 01:01:01 UTC");
    assert_eq!(at(4_107_542_399), "2100-02-28 23:59:59 UTC");
    assert_eq!(at(1_798_761_600), "2027-01-01 00:00:00 UTC");
    assert_eq!(at(1_782_511_872), "2026-06-26 22:11:12 UTC");
}
