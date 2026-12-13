use super::*;

fn set() -> Declared {
    Declared {
        engines: vec![
            DeclaredEngine::new("claude-code", &["subscription", "api-key"]),
            DeclaredEngine::new("acme", &[]),
        ],
    }
}

/// Looking an engine up by name finds a declared one and returns nothing for an
/// undeclared name.
#[test]
fn test_an_engine_is_found_by_its_name_and_a_stranger_is_not() {
    let declared = set();
    assert_eq!(
        declared.engine("acme").map(|e| e.name.as_str()),
        Some("acme")
    );
    assert!(declared.engine("zzz").is_none());
}

/// Engine names list in declaration order, and an empty declaration lists none.
#[test]
fn test_names_come_in_the_order_declared() {
    assert_eq!(set().names(), ["claude-code", "acme"]);
    assert!(Declared::default().names().is_empty());
}

/// An engine's default auth type is the first one it declares, and an engine declaring
/// none has no default.
#[test]
fn test_the_default_auth_type_is_the_first_declared() {
    let declared = set();
    assert_eq!(
        declared.engine("claude-code").unwrap().default_auth(),
        Some("subscription")
    );
    assert_eq!(declared.engine("acme").unwrap().default_auth(), None);
}

/// An engine says which environment variables its auth setting governs, and an engine that says none governs none.
#[test]
fn test_an_engine_governs_the_variables_it_says() {
    let claude = DeclaredEngine::new("claude-code", &["none"]).governing(&["A", "B"]);
    assert_eq!(claude.governed_env, ["A", "B"]);
    assert!(DeclaredEngine::new("acme", &[]).governed_env.is_empty());
}
