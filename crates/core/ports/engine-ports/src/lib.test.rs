use coded_diagnostic::catalog::{check, Problem};
use coded_diagnostic::Diagnostic;

use super::{diagnostic_samples, EN_US};

/// What `check` finds in `ftl`. A `-fix` message is the remedy of the error whose code it follows
/// (the catalog test of the acceptance suite counts its args with its error's), so `check`, which
/// knows no remedy, calls it unsampled when its error is sampled: those are not problems.
fn found(ftl: &str) -> Vec<Problem> {
    let samples = diagnostic_samples();
    let codes: Vec<String> = samples.iter().map(|s| s.code().to_string()).collect();
    check(EN_US.0, ftl, &samples)
        .into_iter()
        .filter(|problem| match problem {
            Problem::Unsampled { id } => !id
                .strip_suffix("-fix")
                .is_some_and(|base| codes.iter().any(|code| code == base)),
            _ => true,
        })
        .collect()
}

/// Every error of this crate has a message that uses exactly its args, and every message is an error's: the
/// catalog is checked under the prefix the codes begin with, which is the name it is exported by.
#[test]
fn the_catalog_has_a_message_for_every_error_of_the_crate_and_no_other() {
    assert_eq!(found(EN_US.1), vec![]);
}

/// The codes keep the prefix of the crate they were first written in, and the catalog is named by it.
#[test]
fn the_catalog_is_named_by_the_prefix_of_the_codes() {
    assert_eq!(EN_US.0, "run-ports");
    for sample in diagnostic_samples() {
        assert!(sample.code().starts_with("run-ports-"), "{}", sample.code());
    }
}

/// A message left out of the catalog is found, and so is one that no error of the crate uses.
#[test]
fn a_missing_message_and_one_nobody_uses_are_found() {
    let samples = diagnostic_samples();
    let code = samples[0].code().to_string();
    let without: String = EN_US
        .1
        .lines()
        .filter(|l| !l.starts_with(&format!("{code} =")))
        .map(|l| format!("{l}\n"))
        .collect();
    let problems = found(&without);
    assert!(
        problems.contains(&Problem::NoMessage { code: code.clone() }),
        "{problems:?}"
    );
    let extra = format!("{}run-ports-nobody-uses = unused\n", EN_US.1);
    let problems = found(&extra);
    assert_eq!(
        problems,
        vec![Problem::Unsampled {
            id: "run-ports-nobody-uses".to_string()
        }]
    );
}
