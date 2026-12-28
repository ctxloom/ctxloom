use super::*;
use std::time::Duration;

const S: Duration = Duration::from_secs(1);

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}
fn at(n: u64) -> At {
    At::from_unix(secs(n))
}
fn patience(first: u64, longest: u64, give_up: u64) -> Patience {
    Patience {
        first: secs(first),
        longest: secs(longest),
        give_up_after: secs(give_up),
    }
}

/// The defaults are the owner's: the longest wait is 5 minutes, a child is given up after 24 hours.
#[test]
fn the_defaults_are_five_minutes_and_a_day() {
    let p = Patience::default();
    assert_eq!(p.longest, secs(300));
    assert_eq!(p.give_up_after, secs(24 * 3600));
    assert!(p.first <= p.longest);
}

/// The waits double from the first and stop at the longest, which is a parameter.
#[test]
fn waits_double_and_stop_at_the_longest() {
    let p = patience(10, 100, 10_000);
    let got: Vec<u64> = (1..=6).map(|t| p.wait(t).as_secs()).collect();
    assert_eq!(got, [10, 20, 40, 80, 100, 100]);
    let q = patience(10, 25, 10_000);
    assert_eq!(
        (1..=4).map(|t| q.wait(t).as_secs()).collect::<Vec<_>>(),
        [10, 20, 25, 25]
    );
}

/// Every try counted, whatever the numbers, gives a wait that never shrinks and never passes the longest; a first wait over the longest is cut to it.
#[test]
fn waits_never_shrink_and_never_pass_the_longest() {
    let firsts = [
        Duration::ZERO,
        Duration::from_nanos(1),
        S,
        secs(7),
        secs(300),
        secs(900),
        Duration::MAX,
    ];
    let longests = [Duration::ZERO, S, secs(180), secs(600), Duration::MAX];
    for first in firsts {
        for longest in longests {
            let p = Patience {
                first,
                longest,
                give_up_after: secs(1),
            };
            let mut before = Duration::ZERO;
            for tries in [0, 1, 2, 3, 10, 31, 32, 33, 64, 1000, u32::MAX] {
                let w = p.wait(tries);
                assert!(w <= longest, "{first:?} {longest:?} try {tries}: {w:?}");
                assert!(w >= before, "{first:?} {longest:?} try {tries} shrank");
                before = w;
            }
            assert_eq!(p.wait(1), first.min(longest));
        }
    }
}

/// The third wait is longer than the first and none passes the longest (the two rows of the scenario).
#[test]
fn the_scenarios_waits_grow() {
    for (give_up, longest) in [(90 * 60, 180), (2 * 24 * 3600, 600)] {
        let p = patience(5, longest, give_up);
        assert!(p.wait(3) > p.wait(1));
        assert!((1..100).all(|t| p.wait(t) <= secs(longest)));
    }
}

/// Before the set time the answer is a try, at a time after now; from the set time on, and not before, it is to give up.
#[test]
fn it_gives_up_at_the_set_time_and_not_before() {
    let p = patience(10, 100, 1000);
    let first = at(5000);
    assert_eq!(p.deadline(first), Some(at(6000)));
    assert_eq!(p.after(first, 1, at(5000)), Next::TryAt(at(5010)));
    assert_eq!(p.after(first, 3, at(5500)), Next::TryAt(at(5540)));
    // the try would fall after the set time: the answer is to give up at it, not before
    assert_eq!(p.after(first, 9, at(5950)), Next::GiveUp { at: at(6000) });
    // one nanosecond before: still not given up, though it will be
    let just_before = At::from_unix(secs(6000) - Duration::from_nanos(1));
    assert!(matches!(p.after(first, 9, just_before), Next::GiveUp { at: t } if t == at(6000)));
    assert!(matches!(p.after(first, 1, at(5000)), Next::TryAt(_)));
    // exactly at it and after it
    assert_eq!(p.after(first, 2, at(6000)), Next::GiveUp { at: at(6000) });
    assert_eq!(p.after(first, 2, at(9999)), Next::GiveUp { at: at(6000) });
}

/// A try that ends before the set time is a try; stepping through every wait reaches the set time and then gives up, once.
#[test]
fn walking_the_waits_ends_in_one_give_up() {
    let p = patience(10, 100, 1000);
    let first = at(0);
    let mut now = first;
    let mut tries = 1;
    let mut started = 0;
    loop {
        match p.after(first, tries, now) {
            Next::TryAt(t) => {
                assert!(t > now && t < at(1000));
                now = t;
                tries += 1;
                started += 1;
            }
            Next::GiveUp { at: t } => {
                assert_eq!(t, at(1000));
                break;
            }
        }
    }
    assert!(started > 5);
    assert_eq!(
        p.after(first, tries, at(1000)),
        Next::GiveUp { at: at(1000) }
    );
}

/// A clock that goes backwards does not panic and does not give up early; one that goes forward by a lot gives up.
#[test]
fn a_clock_that_goes_backwards_neither_panics_nor_gives_up() {
    let p = patience(10, 100, 1000);
    let first = at(5000);
    assert_eq!(p.after(first, 2, at(100)), Next::TryAt(at(120)));
    assert_eq!(p.after(first, 2, At::EPOCH), Next::TryAt(at(20)));
    assert_eq!(p.after(first, 2, at(4999)), Next::TryAt(at(5019)));
    assert_eq!(p.deadline(first), Some(at(6000)));
}

/// Extreme numbers do not panic: no deadline can be formed, so there is no give-up, and a try is still named.
#[test]
fn extreme_numbers_do_not_panic() {
    let forever = Patience {
        first: Duration::MAX,
        longest: Duration::MAX,
        give_up_after: Duration::MAX,
    };
    assert_eq!(forever.deadline(at(5)), None);
    let _ = forever.after(at(5), u32::MAX, at(7));
    let never = Patience {
        first: S,
        longest: secs(5),
        give_up_after: Duration::MAX,
    };
    assert!(matches!(
        never.after(at(5), 3, at(1_000_000)),
        Next::TryAt(_)
    ));
    let late = At::from_unix(Duration::MAX);
    let _ = patience(1, 2, 3).after(late, 5, late);
}
