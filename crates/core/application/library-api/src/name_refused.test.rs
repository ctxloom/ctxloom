use coded_diagnostic::Diagnostic;

use super::NameRefused;

/// Each name refusal has a library-api-prefixed code and a catalog message that mentions every arg it carries.
#[test]
fn test_each_refusal_has_a_prefixed_code_and_a_message_using_its_args() {
    let (_, catalog) = crate::EN_US;
    for (refused, code) in [
        (
            NameRefused::Malformed {
                name: "projects/p/x".to_string(),
            },
            "library-api-name-malformed",
        ),
        (
            NameRefused::WrongKind {
                name: "projects/p/agents/a".to_string(),
                expected: "profile",
                found: "agent",
            },
            "library-api-name-wrong-kind",
        ),
        (
            NameRefused::ForeignProject {
                name: "projects/q/agents/a".to_string(),
                project: "projects/q".to_string(),
                acting: "projects/p".to_string(),
            },
            "library-api-name-foreign-project",
        ),
    ] {
        assert_eq!(refused.code(), code);
        let start = catalog
            .find(&format!("{code} ="))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let message = catalog[start..].split("\nlibrary-api-").next().unwrap();
        for (arg, _) in refused.args() {
            assert!(message.contains(&format!("${arg}")), "{code} lacks {arg}");
        }
    }
}

/// A foreign-project refusal carries the name, the name's project and the acting project, in that order.
#[test]
fn test_a_foreign_name_says_both_projects() {
    let refused = NameRefused::ForeignProject {
        name: "projects/q/agents/a".to_string(),
        project: "projects/q".to_string(),
        acting: "projects/p".to_string(),
    };
    let args: Vec<_> = refused.args().into_iter().map(|(n, _)| n).collect();
    assert_eq!(args, ["name", "project", "acting"]);
}
