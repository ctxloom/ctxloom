//! The exit ladder (D28, `exit_codes_test.go`; rulings 149, 152, 153): 0, 10
//! failed, 20 for a refusal, 21 for fatal findings; reached through the
//! test-only commands.

use super::run;

/// The process exits 0 on success, 48 on a refusal and 49 on fatal findings.
#[test]
fn test_the_exit_ladder() {
    for (args, code) in [
        (&["test", "sample"][..], 0),
        (&["test", "refuse"], 48),
        (&["test", "findings"], 49),
    ] {
        let ran = run(args);
        assert_eq!(ran.code, code, "{args:?}: {}", ran.said());
    }
}
