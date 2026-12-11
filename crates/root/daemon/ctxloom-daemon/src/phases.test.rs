use std::time::Duration;

use super::Phases;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A start-up phase is reported with how long it took since the last one and the total time so far.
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

/// Phases reported from two places share one stopwatch, so the second's time begins where the first
/// ended.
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

/// A clock reading before the last lap yields zero elapsed time rather than a negative one.
#[test]
fn test_a_lap_never_takes_negative_time() {
    let phases = Phases::begin();
    phases.lap_at(ms(50), "a");
    assert_eq!(
        phases.lap_at(ms(40), "b"),
        "start-up: b took 0 ms (40 ms in all)"
    );
}
