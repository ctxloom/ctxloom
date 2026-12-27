//! Every sentence of the first groups of the feature files has a step. That what is expected to pass passes, and that every scenario
//! still tagged `@pending` is red for a reason that is no missing step, is `ctxloom-next`'s `scenarios`: the program with its test
//! seam is what they run against. `next-acceptance pending` shows the same by group.

use next_acceptance::groups::Group;
use next_acceptance::runner::{features_dir, steps_without_a_step};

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
