use super::*;

/// An ask's name is its id with an `ask-` prefix.
#[test]
fn an_asks_name_begins_ask() {
    assert_eq!(ask_name("tidy-wren"), "ask-tidy-wren");
}

/// An approval's resource name parses and prints back unchanged, roots its name claim
/// on itself, and refuses any other shape.
#[test]
fn an_approvals_resource_name_reads_back_and_roots_its_claim_on_itself() {
    let name = ApprovalName::parse("projects/amber/approvals/ask-tidy-wren").unwrap();
    assert_eq!(name.project, "amber");
    assert_eq!(name.ask, "ask-tidy-wren");
    assert_eq!(name.to_string(), "projects/amber/approvals/ask-tidy-wren");
    assert_eq!(
        name_root(&name),
        sessions::root_of("projects/amber/approvals/ask-tidy-wren")
    );
    for bad in [
        "projects/amber/sessions/x",
        "projects//approvals/x",
        "projects/a/approvals/",
        "projects/a/approvals/x/y",
        "amber/approvals/x",
    ] {
        assert_eq!(ApprovalName::parse(bad), None, "{bad}");
    }
}
