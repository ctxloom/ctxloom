//! The one wait every client of the daemon keeps: exponential, capped, and
//! restarted by a connection.

use std::time::Duration;

use crate::backoff::{note_after, Backoff, DEFAULT_WAIT};

const MS: fn(u64) -> Duration = Duration::from_millis;

/// The default five-minute wait starts polling at 50 ms, caps at 2 s and first
/// notes the wait after 1 s.
#[test]
fn a_wait_of_five_minutes_starts_at_fifty_milliseconds_caps_at_two_seconds_and_notes_at_one() {
    assert_eq!(DEFAULT_WAIT, Duration::from_secs(300));
    let mut backoff = Backoff::for_deadline(DEFAULT_WAIT);
    assert_eq!(backoff.next_delay(), MS(50));
    let last = (0..10).map(|_| backoff.next_delay()).last();
    assert_eq!(last, Some(MS(2000)));
    assert_eq!(note_after(DEFAULT_WAIT), Duration::from_secs(1));
}

/// Shorter waits scale the first delay, the cap and the note point down
/// proportionally, and even a zero wait still sleeps a millisecond between
/// looks.
#[test]
fn a_short_wait_scales_its_delays_down_and_never_below_a_millisecond() {
    // Two seconds: a 1 ms first delay (2 s / 6000 is under it), a 13 ms cap.
    let mut backoff = Backoff::for_deadline(Duration::from_secs(2));
    assert_eq!(backoff.next_delay(), MS(1));
    let last = (0..10).map(|_| backoff.next_delay()).last();
    assert_eq!(last, Some(Duration::from_secs(2) / 150));
    assert_eq!(
        note_after(Duration::from_secs(2)),
        Duration::from_secs(2) / 300
    );
    // A minute: 10 ms doubling to 400 ms.
    let mut backoff = Backoff::for_deadline(Duration::from_secs(60));
    assert_eq!(backoff.next_delay(), MS(10));
    assert_eq!((0..10).map(|_| backoff.next_delay()).last(), Some(MS(400)));
    // Nothing at all still waits a millisecond between looks.
    assert_eq!(Backoff::for_deadline(Duration::ZERO).next_delay(), MS(1));
}

/// Each delay doubles the last until it reaches the cap, then stays there.
#[test]
fn the_delays_double_and_stop_at_the_cap() {
    let mut backoff = Backoff::new(MS(50), MS(2000));
    let seen: Vec<Duration> = (0..9).map(|_| backoff.next_delay()).collect();
    assert_eq!(
        seen,
        [50, 100, 200, 400, 800, 1600, 2000, 2000, 2000].map(MS)
    );
}

/// A cap that is not a power-of-two multiple of the start still clamps the last
/// step, so no delay exceeds it.
#[test]
fn a_cap_that_is_not_a_doubling_is_still_the_most_it_waits() {
    let mut backoff = Backoff::new(MS(30), MS(100));
    let seen: Vec<Duration> = (0..4).map(|_| backoff.next_delay()).collect();
    assert_eq!(seen, [30, 60, 100, 100].map(MS));
}

/// A new connection restarts the backoff, so the next delay is the first one
/// again rather than the capped one.
#[test]
fn a_restart_begins_again_from_the_first_delay() {
    let mut backoff = Backoff::for_deadline(DEFAULT_WAIT);
    for _ in 0..10 {
        backoff.next_delay();
    }
    assert_eq!(backoff.next_delay(), MS(2000));
    backoff.restart();
    assert_eq!(backoff.next_delay(), MS(50));
}
