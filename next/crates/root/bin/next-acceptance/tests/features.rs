//! The feature files as a gate: what is expected to pass passes, every scenario still tagged `@pending` is red for a reason that is
//! no missing step, and every sentence of the first groups has a step. `next-acceptance pending` shows the same by group.

use next_acceptance::groups::Group;
use next_acceptance::runner::{features_dir, report, run, steps_without_a_step, Selection};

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

#[test]
fn every_sentence_of_the_first_groups_has_a_step() {
    let missing = steps_without_a_step(&features_dir());
    let of_first_groups: Vec<String> = missing
        .iter()
        .filter(|(_, scenarios)| {
            scenarios.iter().any(|s| {
                [Group::G0, Group::G1, Group::G2, Group::G3]
                    .iter()
                    .any(|g| s.starts_with(&format!("{g:?} ")))
            })
        })
        .map(|(text, scenarios)| format!("{text}  (in {})", scenarios[0]))
        .collect();
    assert!(
        of_first_groups.is_empty(),
        "sentences of G0 to G3 with no step:\n{}",
        of_first_groups.join("\n")
    );
}
