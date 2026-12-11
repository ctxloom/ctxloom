//! Each of the runner's errors has its crate's code and a catalog message
//! that uses exactly its args.

use crate::{diagnostic_samples, EN_US};

/// Each runner error has a `runner-core-` code and an en-US catalog line that mentions exactly the
/// args the error carries, so no message names a missing arg or drops one.
#[test]
fn every_diagnostic_has_a_message_using_exactly_its_args() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "runner-core");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("runner-core-"), "{code} is prefixed");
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
        assert_eq!(args, used, "{code}");
    }
}

/// The runner's errors (tool not granted, feed behind a refused message, feed citing no recorded
/// page, outage warning with no token, no engine to take a feed) keep their stable codes.
#[test]
fn the_runners_errors_have_codes_of_their_own() {
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "runner-core-tool-not-granted",
            "runner-core-feed-behind-refused",
            "runner-core-feed-uncited",
            "runner-core-warning-untokened",
            "runner-core-no-engine",
        ]
    );
}
