use coded_diagnostic::Diagnostic;

use super::RemovedNothing;

// A report-only removal is said under this crate's code, with the command that
// would apply the plan as its one argument, so every frontend says it alike.
#[test]
fn test_removed_nothing_is_a_daemon_api_contract_diagnostic_naming_the_command() {
    let nothing = RemovedNothing {
        command: "ctxloom session remove --session h --yes".to_string(),
    };
    assert_eq!(nothing.code(), "daemon-api-contract-removed-nothing");
    assert_eq!(
        nothing.to_string(),
        "daemon-api-contract-removed-nothing command=\"ctxloom session remove --session h --yes\""
    );
}
