use std::time::Duration;

use futures::FutureExt;

use super::*;

/// A moment that has passed is no wait at all.
#[test]
fn a_moment_that_has_passed_returns_at_once() {
    let clock = SystemClock;
    let past = At::from_unix(clock.now().since_epoch() - Duration::from_secs(1));
    assert!(clock.sleep_until(past).now_or_never().is_some());
    assert!(clock.sleep_until(At::EPOCH).now_or_never().is_some());
}

/// A moment ahead is waited for until the wall clock has reached it, not before.
#[tokio::test]
async fn a_moment_ahead_is_waited_for_by_the_wall_clock() {
    let clock = SystemClock;
    let at = clock.now().checked_add(Duration::from_millis(120)).unwrap();
    clock.sleep_until(at).await;
    assert!(clock.now() >= at);
}

/// The clock reads the machine's wall time, as a duration since the epoch.
#[test]
fn now_is_since_the_unix_epoch() {
    assert!(SystemClock.now() > At::from_unix(Duration::from_secs(1_700_000_000)));
}
