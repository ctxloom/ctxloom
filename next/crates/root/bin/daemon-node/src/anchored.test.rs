//! A clock that stands at another day than the machine's is read from the machine's time and moves as it moves.

use std::sync::Mutex;
use std::time::Duration;

use worker_ports::Clock;
use worker_rules::At;

use super::*;

/// A clock that only the test moves, and that stands in 2027.
struct Moved(Mutex<Duration>);

impl Clock for Moved {
    fn now(&self) -> At {
        At::from_unix(*self.0.lock().unwrap())
    }

    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            // Only the test's own moving makes a moment come: this one is asked for what it is waited until.
            assert!(
                at > self.now(),
                "a moment that is not in the future is slept until"
            );
        })
    }
}

#[test]
fn a_clock_in_another_year_is_read_from_the_machines_time_and_moves_with_the_clock() {
    let far = Arc::new(Moved(Mutex::new(Duration::from_secs(1_798_761_600))));
    let anchored = Anchored::on(far.clone());
    let machine = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    let read = anchored.now().since_epoch();
    let gap = if read > machine {
        read - machine
    } else {
        machine - read
    };
    assert!(gap < Duration::from_secs(5), "{read:?} {machine:?}");
    *far.0.lock().unwrap() += Duration::from_secs(300);
    let moved = anchored.now().since_epoch();
    assert!(
        moved - read >= Duration::from_secs(299),
        "{moved:?} {read:?}"
    );
}

#[test]
fn a_moment_that_is_waited_for_is_the_clocks_own_moment_for_it() {
    let far = Arc::new(Moved(Mutex::new(Duration::from_secs(1_798_761_600))));
    let anchored = Anchored::on(far);
    let at = At::from_unix(anchored.now().since_epoch() + Duration::from_secs(120));
    let own = anchored.of(at);
    let wait = own.since_epoch() - Duration::from_secs(1_798_761_600);
    assert!(
        wait >= Duration::from_secs(119) && wait <= Duration::from_secs(121),
        "{wait:?}"
    );
}
