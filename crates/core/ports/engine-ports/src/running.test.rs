//! The shape of what a dead runner's agent leaves: a claim, and "I cannot tell" as an error with its own code.

use coded_diagnostic::Diagnostic;

use crate::CannotTell;

/// "I cannot tell" has a code of its own, with the file named, so a person is told which file to look at.
#[test]
fn not_being_able_to_tell_names_the_file_under_its_own_code() {
    let error = CannotTell {
        path: "/home/worker/sessions/4242.json".to_string(),
        ext_err_txt: "expected value".to_string(),
    };
    assert_eq!(error.code(), "run-ports-cannot-tell-running");
    let args: Vec<String> = error
        .args()
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect();
    assert_eq!(args, ["path", "ext_err_txt"]);
}
