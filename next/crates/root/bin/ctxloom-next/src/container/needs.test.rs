//! What the start says of the programs of hooks and servers that are not in the box.

use std::path::PathBuf;

use super::{judge, Needed};

fn need(by: &str, program: &str, guard: bool) -> Needed {
    Needed {
        by: by.to_owned(),
        program: program.to_owned(),
        guard,
    }
}

#[test]
fn a_program_the_box_does_not_have_is_said_and_a_mounted_companion_or_a_present_one_is_not() {
    let companions = vec![("ltk".to_owned(), PathBuf::from("/opt/bin/ltk"))];
    let needs = [
        need("hook a/pre_tool", "ltk", false),
        need("hook b/pre_tool", "jq", false),
        need("server s", "absent-server", false),
    ];
    let (said, refusal) = judge(&needs, &companions, &["absent-server".to_owned()]);
    assert_eq!(
        said,
        ["not there: server s calls absent-server, which the box does not have"]
    );
    assert_eq!(refusal, None);
}

#[test]
fn a_guard_whose_program_is_not_there_refuses_the_start() {
    let needs = [
        need("hook g/pre_tool", "no-such-guard", true),
        need("hook h/pre_tool", "no-such-other", false),
    ];
    let missing = ["no-such-guard".to_owned(), "no-such-other".to_owned()];
    let (said, refusal) = judge(&needs, &[], &missing);
    assert_eq!(said.len(), 2);
    let refusal = refusal.expect("a refusal");
    assert!(
        refusal.contains("no-such-guard") && refusal.contains("guard"),
        "{refusal}"
    );
    assert!(!refusal.contains("no-such-other"), "{refusal}");
}
