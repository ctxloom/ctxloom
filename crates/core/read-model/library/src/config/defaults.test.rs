//! The default layer: what it holds, derived from the layers above it and
//! from what the adapters declare, and that its leaves are attributed to it
//! by the graph.

use super::*;
use crate::config::evaluated::LAYER_DEFAULT;
use crate::config::fixture::{declared, evaluated, tree};
use ply::path;

fn text_at(defaults: &Value, path: &str) -> Option<String> {
    let mut here = defaults;
    for key in path.split('.') {
        here = here.entry(key)?;
    }
    here.text()
}

/// Every engine an adapter declares gets a default block with its command, approval
/// timeout and session home, plus the default runtime.
#[test]
fn test_each_declared_engine_has_a_block_of_defaults() {
    let defaults = of(&tree("schema_version: 11\n"), &declared());
    assert_eq!(
        text_at(&defaults, "engines.claude-code.command").as_deref(),
        Some("claude")
    );
    assert_eq!(
        text_at(&defaults, "engines.opencode.command").as_deref(),
        Some("opencode")
    );
    assert_eq!(
        text_at(&defaults, "engines.acme.approval_timeout").as_deref(),
        Some(APPROVAL_TIMEOUT)
    );
    assert_eq!(
        text_at(&defaults, "engines.claude-code.session_home").as_deref(),
        Some(SESSION_HOME)
    );
    assert_eq!(text_at(&defaults, "runtime.use").as_deref(), Some(RUNTIME));
}

/// An engine's default credential type is the first one its adapter declares.
#[test]
fn test_an_engine_s_default_credential_type_is_the_first_its_adapter_declares() {
    let defaults = of(&tree("schema_version: 11\n"), &declared());
    assert_eq!(
        text_at(&defaults, "engines.claude-code.auth.use").as_deref(),
        Some("subscription")
    );
    assert_eq!(
        text_at(&defaults, "engines.opencode.auth.use").as_deref(),
        Some("provider-keys")
    );
    assert_eq!(
        text_at(&defaults, "engines.acme.auth.use").as_deref(),
        Some("badge")
    );
}

/// An agent that names no engine defaults to claude-code; one that names an engine keeps
/// its own.
#[test]
fn test_an_agent_that_names_no_engine_is_given_the_default_one() {
    let said = tree("schema_version: 11\nagents:\n  bare:\n    profiles: [p]\n  bound:\n    engine: { use: opencode }\n");
    let defaults = of(&said, &declared());
    assert_eq!(
        text_at(&defaults, "agents.bare.engine.use").as_deref(),
        Some("claude-code")
    );
    assert_eq!(text_at(&defaults, "agents.bound.engine.use"), None);
}

/// Claude's default permission mode is laid only on agents that use claude-code and where
/// no layer writes any permissions, so it never overrides what a user wrote.
#[test]
fn test_claude_s_default_permissions_are_laid_only_where_no_layer_writes_any() {
    let said = tree("schema_version: 11\nagents:\n  silent:\n    engine: { use: claude-code }\n  writes:\n    engine:\n      use: claude-code\n      claude-code: { permissions: { allow: [Read] } }\n  other:\n    engine: { use: opencode }\n");
    let defaults = of(&said, &declared());
    assert_eq!(
        text_at(
            &defaults,
            "agents.silent.engine.claude-code.permissions.defaultMode"
        )
        .as_deref(),
        Some("acceptEdits")
    );
    assert!(defaults
        .entry("agents")
        .and_then(|a| a.entry("writes"))
        .is_none());
    assert!(defaults
        .entry("agents")
        .and_then(|a| a.entry("other"))
        .is_none());
}

/// A value a layer sets is attributed to that layer, and one it leaves unset is
/// attributed to the default layer.
#[test]
fn test_a_default_value_is_attributed_to_the_default_layer_by_the_graph() {
    let config = evaluated(&[(
        "home",
        "schema_version: 11\nengines:\n  claude-code:\n    command: /mine/claude\n",
    )]);
    let command = config
        .graph()
        .get(&path!("engines.claude-code.command"))
        .unwrap();
    assert_eq!(
        config.graph().layer_name(command.leaves()[0].origin),
        "home"
    );
    let timeout = config
        .graph()
        .get(&path!("engines.claude-code.approval_timeout"))
        .unwrap();
    assert_eq!(
        config.graph().layer_name(timeout.leaves()[0].origin),
        LAYER_DEFAULT
    );
}

/// Defaults do not count as said by any layer: the engines section is unsaid yet still
/// evaluates.
#[test]
fn test_what_the_layers_say_holds_no_default() {
    let config = evaluated(&[("home", "schema_version: 11\n")]);
    assert_eq!(config.said_at(&path!("engines")), None);
    assert!(config.value_at(&path!("engines.claude-code")).is_some());
}
