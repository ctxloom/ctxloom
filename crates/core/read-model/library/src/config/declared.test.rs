//! Open over closed: what the adapters declare is the set, and `schema::ENGINES`
//! is not consulted.

use super::*;
use crate::config::fixture::{declared, tree};

fn refused(text: &str) -> ConfigError {
    check_variants(&tree(text), &declared()).unwrap_err()
}

/// An engine is known exactly when an adapter declares it.
#[test]
fn test_a_declared_engine_is_found_and_an_undeclared_one_is_not() {
    let set = declared();
    assert!(set.engine("acme").is_some());
    assert!(set.engine("zzz").is_none());
}

/// An engine ctxloom never heard of is accepted, in the engines section and in an agent,
/// once an adapter declares it.
#[test]
fn test_a_declared_engine_is_accepted_in_engines_and_in_an_agent() {
    let text = "schema_version: 11\nengines:\n  acme:\n    auth: { use: badge, badge: { env: { ACME_BADGE: x } } }\nagents:\n  a:\n    engine: { use: acme }\n";
    check_variants(&tree(text), &declared()).unwrap();
}

/// An engines entry for an undeclared engine is refused with the unknown-variant code
/// naming the path and the engine.
#[test]
fn test_an_undeclared_engine_block_is_refused_with_a_code() {
    let e = refused("schema_version: 11\nengines:\n  zzz: { command: z }\n");
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&e),
        coded_diagnostic::code!("config-unknown-variant")
    );
    assert!(
        matches!(&e, ConfigError::UnknownVariant { path, found, .. }
        if path == "engines" && found == "zzz"),
        "{e:?}"
    );
}

/// An agent that selects an undeclared engine is refused with the offending path.
#[test]
fn test_an_agent_naming_an_undeclared_engine_is_refused() {
    let e = refused("schema_version: 11\nagents:\n  a:\n    engine: { use: zzz }\n");
    assert!(
        matches!(&e, ConfigError::UnknownVariant { path, found, .. }
        if path == "agents.a.engine.use" && found == "zzz"),
        "{e:?}"
    );
}

/// An engine's `auth.use` must be one of the credential types its adapter declares, and
/// the refusal lists the known ones.
#[test]
fn test_an_auth_type_the_engine_does_not_declare_is_refused() {
    let e = refused("schema_version: 11\nengines:\n  claude-code:\n    auth: { use: badge }\n");
    assert!(
        matches!(&e, ConfigError::UnknownVariant { path, found, known }
        if path == "engines.claude-code.auth.use" && found == "badge" && known.contains("subscription")),
        "{e:?}"
    );
}

/// An agent's `auth.use` is checked against the engine that agent selects, not a global
/// list.
#[test]
fn test_an_agent_s_auth_use_is_judged_against_its_engine_s_types() {
    let ok = "schema_version: 11\nagents:\n  a:\n    engine: { use: opencode }\n    auth: { use: provider-keys }\n";
    check_variants(&tree(ok), &declared()).unwrap();
    let bad = "schema_version: 11\nagents:\n  a:\n    engine: { use: opencode }\n    auth: { use: subscription }\n";
    assert!(matches!(refused(bad), ConfigError::UnknownVariant { .. }));
}

/// An auth block named for a type the engine does not declare is refused even when
/// unselected, catching a typo before it is switched to.
#[test]
fn test_an_unselected_block_named_for_no_declared_type_is_refused() {
    let e = refused("schema_version: 11\nengines:\n  claude-code:\n    auth:\n      use: subscription\n      subscripton: { env: { X: y } }\n");
    assert!(matches!(e, ConfigError::UnknownVariant { .. }));
}
