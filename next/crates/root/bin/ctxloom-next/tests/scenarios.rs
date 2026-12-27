//! The feature files as a gate, against the program with its test seam (a build without it has neither the clock nor the moments the
//! scenarios move): what is expected to pass passes, and every scenario still tagged `@pending` is red for a reason that is no
//! missing step. The scenarios start the real program, its bus and the stand-in agent, a few at a time, and take minutes.
#![cfg(feature = "test-support")]

use next_acceptance::runner::{features_dir, report, run, Selection};

#[test]
fn what_is_not_pending_passes() {
    let outcomes = run(&features_dir(), Selection::Ready);
    let (text, problems) = report(&outcomes, Selection::Ready);
    assert!(problems.is_empty(), "{text}\n{}", problems.join("\n"));
}

#[test]
fn every_pending_scenario_is_red_and_none_is_red_for_want_of_a_step() {
    let outcomes = run(&features_dir(), Selection::Pending);
    assert_eq!(
        outcomes.len(),
        156,
        "the rows of the scenarios of the two feature files that are still tagged @pending: the rows of the scenarios that the program passes with its agent have lost the tag"
    );
    let (text, problems) = report(&outcomes, Selection::Pending);
    assert!(problems.is_empty(), "{text}\n{}", problems.join("\n"));
}
