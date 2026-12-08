use std::time::Duration;

use super::Phases;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// A phase is said with how long it took since the last one, and how long the
// start has gone on in all.
#[test]
fn test_a_phase_is_said_with_its_own_time_and_the_total() {
    let phases = Phases::begin();
    assert_eq!(
        phases.lap_at(ms(120), "the store opened"),
        "start-up: the store opened took 120 ms (120 ms in all)"
    );
    assert_eq!(
        phases.lap_at(ms(1_500), "the listener bound"),
        "start-up: the listener bound took 1380 ms (1500 ms in all)"
    );
}

// Phases said in two places share one stopwatch: the second's time begins
// where the first ended, whoever said it.
#[test]
fn test_phases_cloned_share_one_stopwatch() {
    let phases = Phases::begin();
    let elsewhere = phases.clone();
    phases.lap_at(ms(10), "a");
    assert_eq!(
        elsewhere.lap_at(ms(25), "b"),
        "start-up: b took 15 ms (25 ms in all)"
    );
}

// A clock that reads before the last lap (never, on a monotonic one) takes no
// negative time.
#[test]
fn test_a_lap_never_takes_negative_time() {
    let phases = Phases::begin();
    phases.lap_at(ms(50), "a");
    assert_eq!(
        phases.lap_at(ms(40), "b"),
        "start-up: b took 0 ms (40 ms in all)"
    );
}
