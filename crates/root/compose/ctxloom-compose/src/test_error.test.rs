//! A test error's code and arguments: what the catalog renders it from.

use super::*;

/// Each test error keeps its stable code and argument names, which the message catalog renders it from.
#[test]
fn each_test_error_has_its_stable_code_and_its_arguments() {
    let samples = diagnostic_samples();
    let seen: Vec<(String, Vec<String>)> = samples
        .iter()
        .map(|d| {
            (
                d.code().to_string(),
                d.args().iter().map(|(name, _)| name.to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "ctxloom-compose-seed".to_string(),
                vec!["ext_err_txt".to_string()]
            ),
            (
                "ctxloom-compose-test-refused".to_string(),
                vec!["verb".to_string()]
            ),
            (
                "ctxloom-compose-test-findings".to_string(),
                vec!["count".to_string()]
            ),
            (
                "ctxloom-compose-test-output".to_string(),
                vec!["ext_err_txt".to_string()]
            ),
        ]
    );
}

/// A test error displays as its code and arguments, so an uncatalogued error is still diagnosable.
#[test]
fn a_test_error_displays_as_its_code_and_arguments() {
    let shown = TestError::Findings { count: 7 }.to_string();
    assert!(shown.contains("ctxloom-compose-test-findings"), "{shown}");
    assert!(shown.contains('7'), "{shown}");
}
