//! The generation-11 upcaster, pinned on the OLD shapes: each test writes a
//! file as an older build wrote it and reads what this build makes of it.

use coded_diagnostic::Diagnostic;
use tidemark_files::{DocPath, Value};

use super::*;

fn read_ok(text: &str) -> Layer {
    read(text)
        .unwrap_or_else(|e| panic!("{e}"))
        .expect("a layer")
}

fn at<'a>(layer: &'a Layer, path: &str) -> &'a Value {
    layer
        .tree
        .get(&DocPath::parse(path).unwrap())
        .unwrap_or_else(|| panic!("no {path} in {:?}", layer.tree))
}

fn said(layer: &Layer, path: &str) -> Option<String> {
    layer
        .tree
        .get(&DocPath::parse(path).unwrap())
        .and_then(Value::text)
}

/// An older file is read as a layer stamped with the current generation, remembering the
/// generation it was found at.
#[test]
fn test_a_layer_is_stamped_with_the_current_generation_and_remembers_where_it_was() {
    let layer = read_ok("schema_version: 10\nengines:\n  claude-code:\n    auth: none\n");
    assert_eq!(layer.found, 10);
    assert_eq!(said(&layer, "schema_version").as_deref(), Some("11"));
}

/// A blank or comments-only file is no layer.
#[test]
fn test_a_blank_or_comments_only_file_is_no_layer() {
    assert_eq!(read("").unwrap(), None);
    assert_eq!(read("# nothing yet\n").unwrap(), None);
}

/// A file stamped with a newer generation than this build knows is refused as too new
/// rather than half-read.
#[test]
fn test_a_stamp_past_the_current_generation_is_refused_as_too_new() {
    let e = read("schema_version: 99\nx: 1\n").unwrap_err();
    assert_eq!(e.code(), coded_diagnostic::code!("config-too-new"));
}

/// An unstamped file that has keys counts as generation zero and is refused as too old.
#[test]
fn test_an_unstamped_file_with_keys_is_version_zero_and_too_old() {
    let e = read("engines: {}\n").unwrap_err();
    assert_eq!(e.code(), coded_diagnostic::code!("config-too-old"));
}

/// An old bare `auth: none` or `auth: login` becomes the `auth.use` selector of the same
/// word.
#[test]
fn test_old_bare_auth_none_and_login_lift_to_use() {
    let layer = read_ok(
        "schema_version: 10\nengines:\n  claude-code:\n    auth: none\n  opencode:\n    auth: login\n",
    );
    assert_eq!(
        said(&layer, "engines.claude-code.auth.use").as_deref(),
        Some("none")
    );
    assert_eq!(
        said(&layer, "engines.opencode.auth.use").as_deref(),
        Some("login")
    );
}

/// An old `auth: token` becomes the engine's default credential type, which differs by
/// engine.
#[test]
fn test_old_auth_token_lifts_to_the_engine_s_default_type() {
    let layer = read_ok(
        "schema_version: 10\nengines:\n  claude-code:\n    auth: token\n  opencode:\n    auth: token\n",
    );
    assert_eq!(
        said(&layer, "engines.claude-code.auth.use").as_deref(),
        Some("subscription")
    );
    assert_eq!(
        said(&layer, "engines.opencode.auth.use").as_deref(),
        Some("provider-keys")
    );
}

/// An old `auth.file` becomes the login type with the same path.
#[test]
fn test_old_auth_file_lifts_to_the_login_type_with_its_path() {
    let layer = read_ok(
        "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      file: ~/.claude/.credentials.json\n",
    );
    assert_eq!(
        said(&layer, "engines.claude-code.auth.use").as_deref(),
        Some("login")
    );
    assert_eq!(
        said(&layer, "engines.claude-code.auth.login.file").as_deref(),
        Some("~/.claude/.credentials.json")
    );
}

/// A secret written where an old env list expects a variable name is refused with the
/// rest and never echoed in the error.
#[test]
fn test_an_old_auth_env_list_never_echoes_an_entry_that_is_no_variable_name() {
    let secret = "acceptance-fixture-not-real";
    let text = format!(
        "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      env: [{secret}, ANTHROPIC_API_KEY]\n"
    );
    let e = read(&text).unwrap_err();
    assert!(
        matches!(&e, ConfigError::AuthAmbiguous { names, .. } if names == "ANTHROPIC_API_KEY"),
        "{e:?}"
    );
    assert!(!format!("{e:?}{e}").contains(secret));
}

/// An old `auth.env` name list is never guessed at: it is refused as ambiguous with a fix
/// naming both rewrites.
#[test]
fn test_an_old_auth_env_list_is_refused_as_ambiguous_with_fix_text() {
    for names in ["[ANTHROPIC_API_KEY]", "[A_KEY, B_KEY]"] {
        let text = format!(
            "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      env: {names}\n"
        );
        let e = read(&text).unwrap_err();
        assert_eq!(
            e.code(),
            coded_diagnostic::code!("config-auth-ambiguous"),
            "{names}"
        );
        assert!(
            matches!(&e, ConfigError::AuthAmbiguous { path, .. } if path == "engines.claude-code.auth"),
            "{e:?}"
        );
    }
}

/// An old agent naming an engine and holding engine blocks lifts to `engine.use` plus the
/// blocks, keeping every setting.
#[test]
fn test_an_agent_that_names_an_engine_and_blocks_lifts_to_the_use_form() {
    let layer = read_ok(
        "schema_version: 10\nagents:\n  dev:\n    engine: claude-code\n    profiles: [p]\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          allow: [Read]\n      opencode:\n        model: big\n",
    );
    assert_eq!(
        said(&layer, "agents.dev.engine.use").as_deref(),
        Some("claude-code")
    );
    assert_eq!(
        said(&layer, "agents.dev.engine.claude-code.model").as_deref(),
        Some("haiku")
    );
    assert_eq!(
        said(&layer, "agents.dev.engine.opencode.model").as_deref(),
        Some("big")
    );
    assert!(matches!(
        at(&layer, "agents.dev.engine.claude-code.permissions.allow"),
        Value::Seq(_)
    ));
    assert!(layer
        .tree
        .get(&DocPath::parse("agents.dev.engines").unwrap())
        .is_none());
    assert_eq!(said(&layer, "agents.dev.profiles[0]").as_deref(), Some("p"));
}

/// An old agent with engine blocks but no engine keeps the blocks and gains no `use`.
#[test]
fn test_an_agent_with_blocks_and_no_engine_keeps_them_and_names_no_use() {
    let layer = read_ok(
        "schema_version: 10\nagents:\n  dev:\n    profiles: [p]\n    engines:\n      opencode:\n        model: big\n",
    );
    assert_eq!(
        said(&layer, "agents.dev.engine.opencode.model").as_deref(),
        Some("big")
    );
    assert!(layer
        .tree
        .get(&DocPath::parse("agents.dev.engine.use").unwrap())
        .is_none());
}

/// A file from generation 9 passes through every upcast step in turn and reaches the
/// current shape.
#[test]
fn test_a_generation_9_layer_reaches_the_new_shape_through_every_step() {
    let layer = read_ok(
        "schema_version: 9\nengines:\n  claude-code:\n    env: [HTTPS_PROXY]\n    auth: login\nagents:\n  d:\n    engine: claude-code\n",
    );
    assert_eq!(layer.found, 9);
    assert_eq!(
        said(&layer, "engines.claude-code.env.HTTPS_PROXY").as_deref(),
        Some("${env:HTTPS_PROXY}")
    );
    assert_eq!(
        said(&layer, "engines.claude-code.auth.use").as_deref(),
        Some("login")
    );
    assert_eq!(
        said(&layer, "agents.d.engine.use").as_deref(),
        Some("claude-code")
    );
}

/// An engine-neutral `runtime:` word becomes a `runtime.use` selector at the project,
/// engine and agent levels.
#[test]
fn test_a_runtime_word_lifts_to_use_at_the_project_engine_and_agent() {
    let layer = read_ok(
        "schema_version: 10\nruntime: host\nengines:\n  claude-code:\n    runtime: container-rootless\nagents:\n  d:\n    engine: claude-code\n    runtime: container-rootful\n",
    );
    assert_eq!(said(&layer, "runtime.use").as_deref(), Some("host"));
    assert_eq!(
        said(&layer, "engines.claude-code.runtime.use").as_deref(),
        Some("container-rootless")
    );
    assert_eq!(
        said(&layer, "agents.d.runtime.use").as_deref(),
        Some("container-rootful")
    );
}

/// Upcasting keeps every key: what no step names is carried over as written, with its
/// type.
#[test]
fn test_every_key_no_step_names_survives_with_its_type() {
    let layer = read_ok(
        "schema_version: 10\nnote: kept\nui:\n  list_window: 12\nagents:\n  d:\n    engine: claude-code\n    custom: { deep: [1, 2.5, true] }\n",
    );
    assert_eq!(said(&layer, "note").as_deref(), Some("kept"));
    assert_eq!(*at(&layer, "ui.list_window"), Value::Int(12));
    assert!(matches!(at(&layer, "agents.d.custom.deep"), Value::Seq(items) if items.len() == 3));
}
