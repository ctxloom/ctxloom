use coded_diagnostic::Diagnostic;

use super::{diagnostic_samples, EN_US};

/// Every library-api notice has a code prefixed library-api- and a catalog message referencing exactly the args it carries.
#[test]
fn every_notice_has_a_message_using_exactly_its_args_and_its_code_is_prefixed() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "library-api");
    let samples = diagnostic_samples();
    assert_eq!(samples.len(), 3);
    for sample in samples {
        let code = sample.code();
        assert!(code.starts_with("library-api-"), "{code}");
        let start = catalog
            .find(&format!("{code} ="))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let rest = &catalog[start..];
        let message = rest.split("\nlibrary-api-").next().unwrap_or_default();
        let mut used: Vec<&str> = message
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        names.sort_unstable();
        assert_eq!(names, used, "{code}");
    }
}
