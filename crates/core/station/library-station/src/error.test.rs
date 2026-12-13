//! What a station error says: a port's diagnostic as its own code and flattened args, a refusal as the
//! domain's words, and a kernel rejection as the refusal's name.

use coded_diagnostic::{Arg, Diagnostic};
use library_tree::LibraryTreeRejection;

use super::{refusal_name, StationError};

/// A diagnostic is relayed as its own code, its args flattened in order: a wrapped cause as its code
/// under the arg's name and each of its own args under `<name>.<arg>`.
#[test]
fn a_diagnosed_failure_relays_its_code_and_flattened_args() {
    #[derive(Debug)]
    struct Inner;
    impl std::fmt::Display for Inner {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("inner")
        }
    }
    impl Diagnostic for Inner {
        fn code(&self) -> &str {
            "x-inner"
        }
        fn args(&self) -> Vec<(&str, Arg)> {
            vec![("n", Arg::Int(7))]
        }
    }
    #[derive(Debug)]
    struct Outer;
    impl std::fmt::Display for Outer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("outer")
        }
    }
    impl Diagnostic for Outer {
        fn code(&self) -> &str {
            "x-outer"
        }
        fn args(&self) -> Vec<(&str, Arg)> {
            vec![
                ("tree", "/t".into()),
                ("cause", Arg::Nested(Box::new(Inner))),
            ]
        }
    }
    let error = StationError::diagnosed(&Outer);
    assert_eq!(error.code(), "x-outer");
    let args: Vec<(String, String)> = error
        .args()
        .into_iter()
        .map(|(name, value)| (name.to_string(), format!("{value:?}")))
        .collect();
    let names: Vec<&str> = args.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["tree", "cause", "cause.n"]);
}

/// A domain refusal is said in its own words (its code and args), not as a bare kind name.
#[test]
fn a_refusal_says_its_code_and_args() {
    let error = StationError::Refused(LibraryTreeRejection::PlanStale {
        path: "config.yaml".to_string(),
        expected: "a".to_string(),
        found: "b".to_string(),
    });
    let why = error
        .args()
        .into_iter()
        .find(|(name, _)| *name == "why")
        .map(|(_, value)| format!("{value:?}"))
        .unwrap_or_default();
    assert!(
        why.contains("config.yaml") && why.contains("plan-stale"),
        "{why}"
    );
    assert!(
        !why.contains('{'),
        "no brace for a message to trip on: {why}"
    );
}

/// A kernel rejection is named by its refusal's type, the last segment of its URL.
#[test]
fn a_rejection_is_named_by_its_refusals_type() {
    assert_eq!(
        refusal_name("type.googleapis.com/ctxloom.library.v1.PathPending"),
        "PathPending"
    );
    assert_eq!(refusal_name(""), "");
}
