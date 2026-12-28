//! The alarm clock's time: a sleep that the clock asks for ends at the moment that the clock's reading plus the wait came to, as the
//! clock read it: a clock that a test moves between its reading and its sleep (the alarm is set a moment after the move) must not
//! be slept until a later moment, or the alarm is not looked at until the clock moves again.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::Time as _;
use daemon_node::ClockTime;
use worker_ports::Clock;
use worker_rules::At;

/// A clock that is moved by hand and says what it was asked to sleep until.
#[derive(Default)]
struct Moved {
    now: Mutex<Duration>,
    slept_until: Mutex<Vec<At>>,
}

impl Clock for Moved {
    fn now(&self) -> At {
        At::from_unix(*self.now.lock().unwrap())
    }

    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()> {
        self.slept_until.lock().unwrap().push(at);
        Box::pin(async {})
    }
}

#[test]
fn a_sleep_after_a_reading_ends_at_the_reading_plus_the_wait_though_the_clock_moved_between() {
    let clock = Arc::new(Moved::default());
    *clock.now.lock().unwrap() = Duration::from_secs(100);
    let time = ClockTime::new(clock.clone());
    // The alarm clock reads the time, works out how long until its next alarm, and the clock moves before it sleeps.
    let _ = time.now();
    *clock.now.lock().unwrap() = Duration::from_secs(200);
    drop(time.sleep(Duration::from_secs(10)));
    assert_eq!(
        *clock.slept_until.lock().unwrap(),
        [At::from_unix(Duration::from_secs(110))],
        "the sleep ends at 100 s + 10 s, not at the 200 s the clock has since moved to"
    );
}

#[test]
fn a_sleep_before_any_reading_begins_at_the_clocks_time() {
    let clock = Arc::new(Moved::default());
    *clock.now.lock().unwrap() = Duration::from_secs(5);
    let time = ClockTime::new(clock.clone());
    drop(time.sleep(Duration::from_secs(10)));
    assert_eq!(
        *clock.slept_until.lock().unwrap(),
        [At::from_unix(Duration::from_secs(15))]
    );
}
