//! The diagnostics: each says its code and args, and its message uses exactly them.

use super::{diagnostic_samples, EN_US};
use crate::{branch_for, valid_worker};

#[test]
fn every_sample_displays_its_code_and_its_message_uses_exactly_its_args() {
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in samples {
        let shown = format!("{sample}");
        assert!(shown.starts_with(sample.code()), "{shown}");
        let line = EN_US
            .1
            .lines()
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        names.sort_unstable();
        assert_eq!(names, used, "{}", sample.code());
    }
}

#[test]
fn a_worker_name_that_could_leave_the_trees_folder_is_not_valid() {
    for good in ["amber-quiet-heron", "a", "S_1"] {
        assert!(valid_worker(good), "{good}");
    }
    for bad in ["", "-x", "a/b", "..", "a b", "a.b", "\u{e9}"] {
        assert!(!valid_worker(bad), "{bad}");
    }
}

#[test]
fn the_branch_of_a_worker_is_under_ctxloom() {
    assert_eq!(branch_for("amber-quiet-heron"), "ctxloom/amber-quiet-heron");
}
