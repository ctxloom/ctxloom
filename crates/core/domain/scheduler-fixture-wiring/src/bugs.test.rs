//! The crate's catalog: every bug key has an en-US message using exactly its args.

use coded_diagnostic::Diagnostic as _;

use super::{EN_US, REFUSAL_UNANSWERED};
use crate::domain::Bug;

/// One value of every bug, for the catalog test.
fn samples() -> Vec<Bug> {
    vec![Bug::new(REFUSAL_UNANSWERED)
        .arg("command", "ArmAlarm")
        .arg("refusal", "AlarmIdEmpty")]
}

/// Every bug key has an en-US message using exactly its args, and every catalog message belongs
/// to a bug.
#[test]
fn every_bug_has_a_message_that_uses_exactly_its_args() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "scheduler-fixture-wiring");
    for sample in samples() {
        let code = sample.code();
        assert!(
            code.starts_with("scheduler-fixture-wiring-"),
            "{code} is prefixed"
        );
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code} =")))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let mut args: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        args.sort_unstable();
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(args, used, "{code} uses exactly its args");
    }
    let codes: Vec<String> = samples().iter().map(|s| s.code().to_string()).collect();
    for line in catalog
        .lines()
        .filter(|l| l.contains(" = ") && !l.starts_with('#'))
    {
        let id = line.split(" = ").next().unwrap();
        assert!(codes.iter().any(|c| c == id), "{id} has no sample");
    }
}
