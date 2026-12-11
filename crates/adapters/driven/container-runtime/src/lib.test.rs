//! What the crate's whole surface says it is for: no unused planner left in it.

use super::*;

/// The removed bind-address planner's diagnostics stay out of the catalog and the message
/// file, so no dead error codes linger.
#[test]
fn no_bind_planner_diagnostic_is_in_the_catalog_or_the_messages() {
    let planner_codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .filter(|code| code.starts_with("container-runtime-bind-"))
        .collect();
    assert!(
        planner_codes.is_empty(),
        "the bind planner's diagnostics are still in the catalog: {planner_codes:?}"
    );
    let (_, messages) = EN_US;
    let planner_messages: Vec<&str> = messages
        .lines()
        .filter(|line| line.starts_with("container-runtime-bind-"))
        .collect();
    assert!(
        planner_messages.is_empty(),
        "the bind planner's messages are still in the message file: {planner_messages:?}"
    );
}
