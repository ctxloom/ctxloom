//! The feature files as a gate, against the program with its test seam (a build without it has neither the clock nor the moments the
//! scenarios move): what is expected to pass passes, and every scenario still tagged `@pending` is red for a reason that is no
//! missing step. The scenarios start the real program, its bus and the stand-in agent, a few at a time, and take minutes.
#![cfg(feature = "test-support")]

use next_acceptance::groups::Group;
use next_acceptance::runner::{features_dir, report, run, run_groups, Selection};

#[test]
fn what_is_not_pending_passes() {
    let outcomes = run(&features_dir(), Selection::Ready);
    let (text, problems) = report(&outcomes, Selection::Ready);
    assert!(problems.is_empty(), "{text}\n{}", problems.join("\n"));
}

#[test]
fn every_pending_scenario_is_red_and_none_is_red_for_want_of_a_step() {
    // The scenarios of the groups that are joined (G0 to G2, G4, asks, none of which is pending now, G5's limits, the upgrades and damaged records, and the library's and trust's: 55 rows, all but five of them fail at a sentence that is out of this step). The later groups' are shown by `just next-pending`: waiting for each one
    // of them to fail takes longer than a gate should, and each of them that passes loses its tag then.
    let outcomes = run_groups(
        &features_dir(),
        Selection::Pending,
        &[
            Group::G0,
            Group::G1,
            Group::G2,
            Group::G4,
            Group::G5,
            Group::Upgrades,
            Group::Library,
        ],
    );
    assert_eq!(
        outcomes.len(),
        95,
        "the rows of the scenarios of the two feature files that are still tagged @pending: the rows of the scenarios that the program passes with its agent have lost the tag"
    );
    let (text, problems) = report(&outcomes, Selection::Pending);
    assert!(problems.is_empty(), "{text}\n{}", problems.join("\n"));
}
