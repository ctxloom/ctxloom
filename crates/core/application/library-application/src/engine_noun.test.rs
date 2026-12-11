//! `engine.feature` at the application port: the listing, the show, and the
//! sources of what is shown.

use crate::fakes::{plain, Setup};
use crate::{EngineRow, Library};

fn library(config: &'static str, environ: &'static [(&'static str, &'static str)]) -> Library {
    Setup {
        layers: &[config],
        environ,
        ..Setup::default()
    }
    .library()
}

/// The home layer's config beneath the project's.
fn layered(home: &'static str, project: &'static str) -> Library {
    Setup {
        layers: &[home, project],
        ..Setup::default()
    }
    .library()
}

fn show(config: &'static str, engine: &str) -> EngineRow {
    library(config, &[])
        .engine_show(
            &client_args::Flags {
                trusted: true,
                ..plain()
            },
            engine,
        )
        .result
        .unwrap_or_else(|e| panic!("{e:?}"))
}

/// engine.feature: A project that configures nothing lists the engines on their defaults
#[test]
fn test_the_listing_names_the_public_engines_on_their_defaults() {
    let rows = library("schema_version: 9\n", &[])
        .engine_list(&plain())
        .result
        .unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    for engine in ["claude-code", "opencode"] {
        assert!(names.contains(&engine), "{names:?}");
    }
    let claude = rows.iter().find(|r| r.name == "claude-code").unwrap();
    assert_eq!(claude.command.value, "claude");
    assert_eq!(claude.command.source, "default");
    assert_eq!(claude.runtime.value, "host");
    assert_eq!(claude.runtime.source, "default");
}

/// engine.feature: Each shared setting carries the layer that said it
#[test]
fn test_each_shared_setting_carries_the_layer_that_said_it() {
    // the program an engine runs is the home layer's to name (ruling 46)
    let row = layered(
        "schema_version: 9\nengines:\n  claude-code:\n    command: /opt/claude/bin/claude\n",
        "schema_version: 9\nruntime: host\nengines:\n  claude-code:\n    env: [HTTPS_PROXY]\n",
    )
    .engine_show(
        &client_args::Flags {
            trusted: true,
            ..plain()
        },
        "claude-code",
    )
    .result
    .unwrap();
    assert_eq!(row.command.value, "/opt/claude/bin/claude");
    assert_eq!(row.command.source, "layer-0.yaml");
    assert_eq!(row.session_home.source, "default");
    assert_eq!(row.runtime.source, "layer-1.yaml");
    assert_eq!(row.env.value, ["HTTPS_PROXY"]);
}

/// engine.feature: An agent's runtime that replaces the engine's is shown as an override
#[test]
fn test_an_agent_s_settings_are_listed_with_sources_and_a_weaker_runtime_says_so() {
    let row = show(
        "schema_version: 9\nengines:\n  claude-code:\n    runtime: container-rootless\nagents:\n  loose:\n    engine: claude-code\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n  other:\n    engine: claude-code\n    runtime: container-rootful\n  kept:\n    engine: claude-code\n",
        "claude-code",
    );
    let agent = |name: &str| row.agents.iter().find(|a| a.name == name).unwrap();
    let loose = &agent("loose").settings;
    assert_eq!(loose.model.value.as_deref(), Some("haiku"));
    assert_eq!(loose.model.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(loose.runtime.value, "host");
    assert_eq!(
        loose.runtime.overrides.as_deref(),
        Some("container-rootless")
    );
    assert_eq!(loose.runtime.change, Some("weakens"));
    assert_eq!(agent("other").settings.runtime.change, Some("weakens"));
    let kept = &agent("kept").settings;
    assert_eq!(kept.runtime.value, "container-rootless");
    assert_eq!(kept.runtime.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(kept.model.value, None);
    assert_eq!(kept.model.source, "default");
    assert_eq!(
        kept.permissions.value,
        Some(serde_json::json!({"defaultMode": "acceptEdits"}))
    );
    assert_eq!(kept.permissions.line, "{defaultMode: acceptEdits}");
}

/// Ruling 57: an engine's agents are those bound to it and those with a block
/// for it (they run on it under `run --engine`), each with the values its block
/// for THIS engine gives (agent), else the engine's defaults (default).
#[test]
fn test_an_engine_lists_the_agents_with_a_block_for_it_with_that_blocks_values() {
    let config = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: haiku\n      opencode:\n        model: opencode/big-pickle\n        permissions:\n          edit: deny\n          bash:\n            \"*\": ask\n  plain:\n    engine: claude-code\n  own:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: sonnet\n";
    let row = show(config, "opencode");
    let names: Vec<&str> = row.agents.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["dev"]);
    let dev = &row.agents[0].settings;
    assert_eq!(dev.model.value.as_deref(), Some("opencode/big-pickle"));
    assert_eq!(dev.model.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(dev.effort.value, None);
    assert_eq!(dev.effort.source, "default");
    // Owner rulings 135, 137: the engine's own document, as written.
    assert_eq!(
        dev.permissions.value,
        Some(serde_json::json!({"edit": "deny", "bash": {"*": "ask"}}))
    );
    assert_eq!(dev.permissions.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(dev.permissions.line, "{bash: {*: ask}, edit: deny}");
    let row = show(config, "claude-code");
    let dev = row.agents.iter().find(|a| a.name == "dev").unwrap();
    assert_eq!(dev.settings.model.value.as_deref(), Some("haiku"));
    assert_eq!(dev.settings.permissions.source, "default");
}

/// engine.feature: Showing an engine ctxloom does not drive is refused, naming the engines it does
#[test]
fn test_an_engine_nobody_drives_is_refused_naming_the_engines() {
    let refused = library("schema_version: 9\n", &[])
        .engine_show(&plain(), "gpt-9")
        .result
        .err()
        .map(|e| format!("{e:?}"))
        .unwrap();
    assert!(refused.contains("gpt-9"), "{refused}");
    assert!(refused.contains("claude-code"), "{refused}");
    assert!(refused.contains("opencode"), "{refused}");
}

/// engine.feature: auth is a source, and status reads it without revealing it
#[test]
fn test_auth_state_reads_the_source_and_names_the_variable_never_its_value() {
    let config = "schema_version: 9\n";
    let row = library(
        config,
        &[
            ("CLAUDE_CODE_OAUTH_TOKEN", ""),
            ("ANTHROPIC_API_KEY", "sk-fixture"),
        ],
    )
    .engine_show(&plain(), "claude-code")
    .result
    .unwrap();
    // claude-code's default credential type is `subscription`; an API-key-only
    // user is reported missing until `use: api-key` (owner ruling 2026-12-06)
    assert_eq!(row.auth.source, "default");
    assert_eq!(row.auth.state, "missing");
    assert!(!format!("{row:?}").contains("sk-fixture"));
    let token = library(config, &[("CLAUDE_CODE_OAUTH_TOKEN", "sk-oauth")])
        .engine_show(&plain(), "claude-code")
        .result
        .unwrap();
    assert_eq!(token.auth.state, "present");
    assert!(!format!("{token:?}").contains("sk-oauth"));
    let none = show(
        "schema_version: 11\nengines:\n  claude-code:\n    auth: { use: none }\n",
        "claude-code",
    );
    assert_eq!(none.auth.state, "not-needed");
    let missing = library(
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key: { env: { TEAM_TOKEN: \"${env:TEAM_TOKEN}\" } }\n",
        &[("CLAUDE_CODE_OAUTH_TOKEN", "sk-other")],
    )
    .engine_show(&plain(), "claude-code")
    .result
    .unwrap();
    assert_eq!(missing.auth.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(missing.auth.state, "missing");
}

/// hand-test 2026-11-10: opencode's built-in keys are optional (rulings 69,
/// 79), so with none exported it needs none, as `doctor --check credentials` and doctor say;
/// one exported is present by its name; a source the config names is required.
#[test]
fn test_opencode_with_no_key_exported_needs_none() {
    let keyless = show(
        "schema_version: 9
",
        "opencode",
    );
    assert_eq!(keyless.auth.source, "default");
    assert_eq!(keyless.auth.state, "not-needed");
    let keyed = library(
        "schema_version: 9
",
        &[("OPENAI_API_KEY", "sk-fixture")],
    )
    .engine_show(&plain(), "opencode")
    .result
    .unwrap();
    assert_eq!(keyed.auth.state, "present");
    let named = show(
        "schema_version: 11
engines:
  opencode:
    auth:
      use: provider-keys
      provider-keys: { env: { TEAM_KEY: '${env:TEAM_KEY}' } }
",
        "opencode",
    );
    assert_eq!(named.auth.state, "missing");
}

/// A credential file named under `~/` is the user's, found beneath HOME (and
/// never a value): the human's own session may share it.
#[test]
fn test_a_login_file_under_home_is_found_beneath_home() {
    let (library, mem) = Setup {
        layers: &[
            "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: login\n      login: { file: ~/.acme/c.json }\n",
            "schema_version: 9\n",
        ],
        environ: &[("PATH", "/bin"), ("HOME", "/home/u")],
        ..Setup::default()
    }
    .fixture();
    let missing = library
        .engine_show(&plain(), "claude-code")
        .result
        .unwrap()
        .auth;
    assert_eq!(missing.state, "missing");
    mem.put_user("/home/u/.acme/c.json", b"{}", false);
    let present = library
        .engine_show(&plain(), "claude-code")
        .result
        .unwrap()
        .auth;
    assert_eq!(present.state, "present");
}

/// Windows exports USERPROFILE, not HOME: `~/` resolves beneath it there, and
/// HOME wins where both are set.
#[test]
fn test_a_login_file_under_tilde_resolves_beneath_userprofile_when_home_is_unset() {
    let fixture = |environ: &'static [(&'static str, &'static str)]| {
        Setup {
            layers: &[
                "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: login\n      login: { file: ~/.acme/c.json }\n",
                "schema_version: 9\n",
            ],
            environ,
            ..Setup::default()
        }
        .fixture()
    };
    let state = |library: &Library| {
        library
            .engine_show(&plain(), "claude-code")
            .result
            .unwrap()
            .auth
            .state
    };
    let (library, mem) = fixture(&[("PATH", "/bin"), ("USERPROFILE", "/users/u")]);
    mem.put_user("/users/u/.acme/c.json", b"{}", false);
    assert_eq!(state(&library), "present");
    let (library, mem) = fixture(&[
        ("PATH", "/bin"),
        ("HOME", "/home/u"),
        ("USERPROFILE", "/users/u"),
    ]);
    mem.put_user("/users/u/.acme/c.json", b"{}", false);
    assert_eq!(state(&library), "missing", "HOME wins over USERPROFILE");
}

/// The auth setting says the credential type in force and the blocks the
/// layers hold for it (names and templates, never a value).
#[test]
fn test_an_auth_setting_is_the_selected_type_and_its_blocks() {
    let row = |home: &'static str| {
        layered(home, "schema_version: 11\n")
            .engine_show(&plain(), "claude-code")
            .result
            .unwrap()
            .auth
    };
    let none = row("schema_version: 11\nengines:\n  claude-code:\n    auth: { use: none }\n");
    assert_eq!((none.selected.as_str(), none.state), ("none", "not-needed"));
    assert_eq!(none.blocks, serde_json::json!({}));
    let keyed = row("schema_version: 11\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key: { env: { A: \"${env:A}\" } }\n");
    assert_eq!(keyed.selected, "api-key");
    assert_eq!(
        keyed.blocks,
        serde_json::json!({"api-key": {"env": {"A": "${env:A}"}}})
    );
    let builtin = row("schema_version: 11\n");
    assert_eq!(builtin.selected, "subscription");
    assert_eq!(builtin.source, "default");
}

/// Ruling 66: an agent's env is the engine's merged with its own, and each
/// name says the layer it came from (engine show, agent show, the dry run).
#[test]
fn test_an_agent_s_env_is_merged_and_each_name_says_its_layer() {
    let row = show(
        "schema_version: 9\nengines:\n  claude-code:\n    env: [HTTPS_PROXY]\nagents:\n  dev:\n    engine: claude-code\n    env: [ALPHA]\n",
        "claude-code",
    );
    let env = &row
        .agents
        .iter()
        .find(|a| a.name == "dev")
        .unwrap()
        .settings
        .env;
    assert_eq!(env.value, ["HTTPS_PROXY", "ALPHA"]);
    assert_eq!(env.source, "/p/.ctxloom/layer-0.yaml");
    let keys: Vec<(&str, &str)> = env
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.source.as_str()))
        .collect();
    assert_eq!(
        keys,
        [
            ("HTTPS_PROXY", "/p/.ctxloom/layer-0.yaml"),
            ("ALPHA", "/p/.ctxloom/layer-0.yaml")
        ]
    );
}

/// Owner ruling of 2026-11-13: each agent of an engine carries its
/// session_home with the layer that said it
#[test]
fn test_an_engine_s_agents_carry_their_session_home_and_its_source() {
    // `host` is the home layer's to say (ruling 46)
    let row = layered(
        "schema_version: 9\nengines:\n  claude-code:\n    session_home: host\nagents:\n  own:\n    engine: claude-code\n    session_home: session\n  kept:\n    engine: claude-code\n",
        "schema_version: 9\n",
    )
    .engine_show(&plain(), "claude-code")
    .result
    .unwrap();
    let agent = |name: &str| &row.agents.iter().find(|a| a.name == name).unwrap().settings;
    assert_eq!(agent("own").session_home.value, "session");
    assert_eq!(agent("own").session_home.source, "layer-0.yaml");
    assert_eq!(agent("kept").session_home.value, "host");
    assert_eq!(agent("kept").session_home.source, "layer-0.yaml");
    assert_eq!(row.session_home.value, "host");
}

/// OD-41 (D16): an engine's approval_timeout is listed as written with the
/// layer that said it, `5m` by default; each agent of it shows the same.
#[test]
fn test_an_engines_approval_timeout_is_shown_with_its_layer() {
    let unsaid = show("schema_version: 9\n", "opencode");
    assert_eq!(unsaid.approval_timeout.value, "5m");
    assert_eq!(unsaid.approval_timeout.source, "default");
    let row = show(
        "schema_version: 9\nengines:\n  claude-code:\n    approval_timeout: now\nagents:\n  dev:\n    engine: claude-code\n",
        "claude-code",
    );
    assert_eq!(row.approval_timeout.value, "now");
    assert_eq!(row.approval_timeout.source, "/p/.ctxloom/layer-0.yaml");
    let dev = &row
        .agents
        .iter()
        .find(|a| a.name == "dev")
        .unwrap()
        .settings;
    assert_eq!(dev.approval_timeout.value, "now");
    assert_eq!(dev.approval_timeout.source, "/p/.ctxloom/layer-0.yaml");
}
