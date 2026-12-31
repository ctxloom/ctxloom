//! The policy of keeping the proxy up: started again when it ends, given up after three failed starts in a row, and never more.

use std::path::Path;

use std::time::Duration;

use super::{keep_up, log_path, Looked, Waited, Watch, FAILED_STARTS};

fn failing(why: &str) -> impl FnMut() -> Result<(), String> + '_ {
    move || Err(why.to_owned())
}

#[test]
fn a_proxy_that_runs_is_left_and_one_that_ended_is_started_again() {
    let mut watch = Watch::default();
    let mut calls = 0;
    assert_eq!(
        watch.look(true, &mut || {
            calls += 1;
            Ok(())
        }),
        Looked::Fine
    );
    assert_eq!(calls, 0);
    assert_eq!(
        watch.look(false, &mut || {
            calls += 1;
            Ok(())
        }),
        Looked::Restarted
    );
    assert_eq!(calls, 1);
}

#[test]
fn the_third_failed_start_in_a_row_gives_up_and_nothing_is_tried_after_it() {
    let mut watch = Watch::default();
    assert_eq!(watch.look(false, &mut failing("no")), Looked::Failed(1));
    assert_eq!(watch.look(false, &mut failing("no")), Looked::Failed(2));
    assert_eq!(
        watch.look(false, &mut failing("it did not say ready")),
        Looked::GaveUp("it did not say ready".to_owned())
    );
    let mut tried = false;
    assert_eq!(
        watch.look(false, &mut || {
            tried = true;
            Ok(())
        }),
        Looked::Fine
    );
    assert!(!tried, "given up is given up");
    assert_eq!(FAILED_STARTS, 3);
}

#[test]
fn failures_that_are_not_in_a_row_do_not_add_up() {
    let mut watch = Watch::default();
    assert_eq!(watch.look(false, &mut failing("no")), Looked::Failed(1));
    assert_eq!(watch.look(false, &mut failing("no")), Looked::Failed(2));
    assert_eq!(watch.look(false, &mut || Ok(())), Looked::Restarted);
    assert_eq!(watch.look(false, &mut failing("no")), Looked::Failed(1));
}

#[test]
fn the_log_lies_beside_the_run_s_record() {
    assert_eq!(
        log_path(Path::new("/d/runners/a-b.1.door")),
        Path::new("/d/runners/a-b.1.proxy.log")
    );
}

#[test]
fn what_an_ended_proxy_said_is_kept_once_for_each_box_and_never_after_the_giving_up() {
    let mut watch = Watch::default();
    assert!(!watch.log_due(true));
    assert!(
        watch.log_due(false),
        "the first look at an ended box keeps its log"
    );
    assert!(!watch.log_due(false), "and not again while it stays ended");
    assert_eq!(watch.look(false, &mut || Ok(())), Looked::Restarted);
    assert!(!watch.log_due(true));
    assert!(
        watch.log_due(false),
        "another box that ended has its own log"
    );
    for _ in 0..FAILED_STARTS {
        let _ = watch.look(false, &mut failing("no"));
    }
    assert!(!watch.log_due(true));
    assert!(
        !watch.log_due(false),
        "after the giving up nothing is appended again"
    );
}

#[test]
fn after_the_giving_up_the_watch_returns_and_does_not_go_round_without_a_pause() {
    // A box that has ended is waited for and is ended at once, every time: after the giving up, the loop must not ask again.
    let mut waits = 0;
    let mut starts = 0;
    let mut watch = Watch::default();
    keep_up(
        Duration::ZERO,
        || {
            waits += 1;
            assert!(waits < 50, "the watch goes on after the giving up");
            Waited::Ended
        },
        || {
            starts += 1;
            Some(watch.look(false, &mut failing("it did not say ready")))
        },
    );
    assert_eq!(starts, FAILED_STARTS as usize);
    assert_eq!(waits, FAILED_STARTS as usize);
}

#[test]
fn a_way_that_was_taken_away_ends_the_watch_and_a_wait_that_cannot_be_answered_is_asked_again() {
    let mut answers = vec![Waited::Unanswered, Waited::StillRuns, Waited::WayGone].into_iter();
    keep_up(
        Duration::ZERO,
        || answers.next().expect("no more asks after the way is gone"),
        || panic!("nothing ended"),
    );
}
