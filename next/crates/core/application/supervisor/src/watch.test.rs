use super::*;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}
fn at(n: u64) -> At {
    At::from_unix(secs(n))
}
fn watch() -> Watch {
    Watch::new(
        Patience {
            first: secs(5),
            longest: secs(300),
            give_up_after: secs(1),
        },
        secs(600),
    )
}

/// A program never started is started at once.
#[test]
fn a_program_that_was_never_started_is_due() {
    assert_eq!(watch().due(at(0)), Due::Now);
}

/// A running program is not due, and an ended one is due after the first wait.
#[test]
fn an_ended_program_is_due_after_the_first_wait() {
    let mut w = watch();
    w.running(at(100));
    assert_eq!(w.due(at(100)), Due::Running);
    assert_eq!(w.ended(at(110)), at(115));
    assert_eq!(w.due(at(114)), Due::At(at(115)));
    assert_eq!(w.due(at(115)), Due::Now);
}

/// Crashes in a row wait twice as long each, up to the longest, and go on at the longest for ever: no count gives up.
#[test]
fn waits_grow_to_the_longest_and_never_give_up() {
    let mut w = watch();
    let mut now = at(0);
    let mut waits = vec![];
    for _ in 0..2000 {
        let next = w.not_started(now);
        waits.push(next.since_epoch() - now.since_epoch());
        now = next;
    }
    assert_eq!(&waits[..8], &[5, 10, 20, 40, 80, 160, 300, 300].map(secs));
    assert!(waits.windows(2).all(|p| p[0] <= p[1]));
    assert_eq!(waits[1999], secs(300));
    // Long past the give-up time of the patience: still a try, not an end.
    assert_eq!(w.due(now), Due::Now);
}

/// A program that ran well for the set time starts anew at the first wait; one that ran less does not.
#[test]
fn a_run_of_well_long_starts_the_waits_anew_and_a_shorter_one_does_not() {
    let after_run = |ran: u64| {
        let mut w = watch();
        let mut now = at(0);
        for _ in 0..5 {
            now = w.not_started(now); // waits 5, 10, 20, 40, 80
        }
        w.running(now);
        let ended = now.checked_add(secs(ran)).unwrap();
        w.ended(ended).since_epoch() - ended.since_epoch()
    };
    assert_eq!(after_run(599), secs(160));
    assert_eq!(after_run(600), secs(5));
}

/// A clock that went back is a shorter run, not a panic and not a long one.
#[test]
fn a_clock_that_went_back_does_not_pass_for_a_good_run() {
    let mut w = watch();
    w.running(at(10_000));
    assert_eq!(w.ended(at(5)), at(10));
}

/// A wait that cannot be added to the moment is the moment itself: the try is due at once, not lost.
#[test]
fn a_moment_that_cannot_be_added_to_is_due_at_once() {
    let mut w = watch();
    let end = At::from_unix(Duration::MAX);
    assert_eq!(w.not_started(end), end);
}
