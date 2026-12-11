//! The engines schema's resolution, isolation guard and auth source (owner
//! rulings 40-44), over the evaluated configuration: each test writes a
//! config and reads what an agent runs with and the layer that said it.

use super::*;
use crate::config::defaults;
use crate::config::evaluated::NamedLayer;
use crate::config::fixture::{declared, evaluated, tree};

fn config(text: &str) -> Evaluated {
    evaluated(&[("home", text)])
}

fn of(text: &str, agent: &str) -> Effective {
    effective(&config(text), agent).unwrap_or_else(|e| panic!("{e:?}"))
}

fn text(value: &str, layer: &str) -> Sourced<String> {
    Sourced::of(value.to_string(), layer)
}

fn variables(entries: &[Entry]) -> Vec<String> {
    entries.iter().map(|e| e.variable.clone()).collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn claude_default() -> Option<Sourced<Value>> {
    defaults::permissions("claude-code").map(|value| Sourced {
        value,
        layer: "default".to_string(),
    })
}

const BARE: &str = "schema_version: 11\nagents:\n  dev:\n    engine: { use: claude-code }\n";

/// An agent that sets nothing runs on the built-in defaults: no model or effort flag,
/// Claude's default permissions, host runtime and the engine's own command, session home,
/// credential and approval timeout, each attributed to the default layer.
#[test]
fn test_an_agent_that_says_nothing_runs_on_the_built_in_defaults() {
    let e = of(BARE, "dev");
    assert_eq!(e.engine, text("claude-code", "home"));
    assert_eq!(e.model, None);
    assert_eq!(e.effort, None);
    assert_eq!(e.permissions, claude_default());
    assert_eq!(e.runtime, text("host", "default"));
    assert_eq!(e.runtime_override, Override::Inherited);
    assert!(e.env_keys.is_empty());
    assert_eq!(e.env.layer, "default");
    assert_eq!(e.command, text("claude", "default"));
    assert_eq!(e.session_home, text("session", "default"));
    assert_eq!(
        e.auth,
        Sourced::of(
            AuthSource::Credential {
                env: names(&["CLAUDE_CODE_OAUTH_TOKEN"]),
                file: None
            },
            "default"
        )
    );
    assert_eq!(e.approval_timeout, text("5m", "default"));
}

/// An agent that names no engine runs on the default engine, and that choice is
/// attributed to the default layer.
#[test]
fn test_an_agent_that_names_no_engine_is_on_the_default_engine_said_by_the_default() {
    let e = of(
        "schema_version: 11\nagents:\n  dev:\n    profiles: [p]\n",
        "dev",
    );
    assert_eq!(e.engine, text("claude-code", "default"));
    assert_eq!(e.command, text("claude", "default"));
}

/// An agent's own model, effort and permissions are used and attributed to the layer that
/// said them.
#[test]
fn test_an_agent_s_model_effort_and_permissions_are_its_own() {
    let e = of(
        "schema_version: 11\nagents:\n  dev:\n    engine:\n      use: claude-code\n      claude-code:\n        model: opus\n        effort: high\n        permissions: { allow: [Read] }\n",
        "dev",
    );
    assert_eq!(e.model, Some(text("opus", "home")));
    assert_eq!(e.effort, Some(text("high", "home")));
    let permissions = e.permissions.unwrap();
    assert_eq!(permissions.layer, "home");
    assert!(permissions.value.entry("allow").is_some());
}

/// Only the block of the engine the agent runs on is read; another engine's block is
/// ignored.
#[test]
fn test_only_the_block_of_the_engine_run_on_is_read() {
    let e = of(
        "schema_version: 11\nagents:\n  dev:\n    engine:\n      use: opencode\n      claude-code: { model: opus }\n      opencode: { model: big }\n",
        "dev",
    );
    assert_eq!(e.model, Some(text("big", "home")));
    assert_eq!(e.permissions, None, "opencode has no default document");
}

/// Asking for an agent on another engine takes the agent's block for that engine, the
/// engine's own settings and the passthrough variables, attributed to the `--engine`
/// flag.
#[test]
fn test_an_agent_on_another_engine_takes_its_block_for_that_engine() {
    let doc = "schema_version: 11\nengines:\n  opencode:\n    command: oc\n    env: { A: \"${env:A}\" }\nagents:\n  dev:\n    engine:\n      use: claude-code\n      claude-code: { model: opus }\n      opencode: { model: big }\n    env: { B: \"${env:B}\" }\n";
    let e = effective_on(&config(doc), "dev", "opencode").unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(e.engine, text("opencode", "--engine"));
    assert_eq!(e.model, Some(text("big", "home")));
    assert_eq!(e.command, text("oc", "home"));
    assert_eq!(variables(&e.env_entries), ["A", "B"]);
}

/// An agent with no block for the requested engine runs on that engine's defaults.
#[test]
fn test_an_agent_with_no_block_for_the_engine_runs_on_its_defaults() {
    let e = effective_on(&config(BARE), "dev", "opencode").unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(e.model, None);
    assert_eq!(e.permissions, None);
}

/// Naming the agent's own engine gives exactly its normal effective settings.
#[test]
fn test_an_agent_on_its_own_engine_by_name_is_its_effective_settings() {
    let all = config(BARE);
    assert_eq!(
        effective_on(&all, "dev", "claude-code").unwrap(),
        effective(&all, "dev").unwrap()
    );
}

/// The engine asked for replaces the agent's choice, and naming the default engine an
/// agent already had keeps that engine's own attribution.
#[test]
fn test_the_engine_asked_for_is_the_agent_s_unless_it_is_the_default_it_already_had() {
    let none = "schema_version: 11\nagents:\n  dev:\n    profiles: [p]\n";
    let e = effective_on(&config(none), "dev", "claude-code").unwrap();
    assert_eq!(e.engine, text("claude-code", "default"));
    let named = effective_on(&config(BARE), "dev", "claude-code").unwrap();
    assert_eq!(named.engine, text("claude-code", "home"));
}

/// Running an agent on an engine no adapter drives is refused, listing the known engines.
#[test]
fn test_an_agent_on_an_engine_nobody_drives_is_refused() {
    let error = effective_on(&config(BARE), "dev", "zzz").unwrap_err();
    assert!(
        matches!(&error, EngineError::UnknownEngine { engine, known }
        if engine == "zzz" && known.contains(&"opencode".to_string())),
        "{error:?}"
    );
}

/// Asking for effective settings of an agent that does not exist is refused as
/// agent-not-found.
#[test]
fn test_an_agent_that_does_not_exist_is_refused() {
    assert_eq!(
        effective(&config(BARE), "ghost").unwrap_err(),
        EngineError::AgentNotFound {
            name: "ghost".to_string()
        }
    );
}

/// The engine block supplies the command, session home and approval timeout.
#[test]
fn test_the_engine_block_supplies_command_session_home_and_approval_timeout() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    command: /opt/claude\n    session_home: host\n    approval_timeout: 30s\nagents:\n  dev:\n    engine: { use: claude-code }\n",
        "dev",
    );
    assert_eq!(e.command, text("/opt/claude", "home"));
    assert_eq!(e.session_home, text("host", "home"));
    assert_eq!(e.approval_timeout, text("30s", "home"));
}

/// An agent overrides each engine key separately and keeps the engine's for those it does
/// not say.
#[test]
fn test_an_agent_overrides_every_engine_key_per_key() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    command: /opt/claude\n    session_home: host\n    approval_timeout: 30s\nagents:\n  dev:\n    command: /mine/claude\n    approval_timeout: now\n    engine: { use: claude-code }\n",
        "dev",
    );
    assert_eq!(e.command, text("/mine/claude", "home"));
    assert_eq!(e.session_home, text("host", "home"));
    assert_eq!(e.approval_timeout, text("now", "home"));
}

/// An approval timeout that does not parse falls back to the default span, while `now` is
/// zero and a duration is read as written.
#[test]
fn test_an_approval_timeout_that_does_not_read_is_the_default() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    approval_timeout: soon\nagents:\n  dev:\n    engine: { use: claude-code }\n",
        "dev",
    );
    assert_eq!(e.approval_timeout, text("soon", "home"));
    assert_eq!(span_of("soon"), APPROVAL_TIMEOUT_DEFAULT);
    assert_eq!(span_of("now"), Duration::ZERO);
    assert_eq!(span_of("30s"), Duration::from_secs(30));
}

/// Runtime is the agent's, else the engine's, else the project's, else host, and says
/// which key supplied it.
#[test]
fn test_runtime_is_the_agent_s_else_the_engine_s_else_the_project_s_else_host() {
    let doc = |engine: &str, project: &str, agent: &str| {
        format!(
            "schema_version: 11\n{project}engines:\n  claude-code:\n{engine}agents:\n  dev:\n    engine: {{ use: claude-code }}\n{agent}"
        )
    };
    let e = of(&doc("    env: {}\n", "", ""), "dev");
    assert_eq!(e.runtime, text("host", "default"));
    let e = of(
        &doc(
            "    env: {}\n",
            "runtime: { use: container-rootless }\n",
            "",
        ),
        "dev",
    );
    assert_eq!(
        (e.runtime.value.as_str(), e.runtime_at.as_str()),
        ("container-rootless", "runtime.use")
    );
    let e = of(
        &doc(
            "    runtime: { use: container-rootful }\n",
            "runtime: { use: container-rootless }\n",
            "",
        ),
        "dev",
    );
    assert_eq!(
        (e.runtime.value.as_str(), e.runtime_at.as_str()),
        ("container-rootful", "engines.claude-code.runtime.use")
    );
    let e = of(
        &doc(
            "    runtime: { use: container-rootful }\n",
            "",
            "    runtime: { use: host }\n",
        ),
        "dev",
    );
    assert_eq!(
        (e.runtime.value.as_str(), e.runtime_at.as_str()),
        ("host", "agents.dev.runtime.use")
    );
}

/// An agent that overrides the engine's runtime says what it replaced and whether that
/// weakens isolation; restating the same value is no change.
#[test]
fn test_an_agent_override_of_runtime_is_exact_and_says_what_it_replaced() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    runtime: { use: container-rootless }\nagents:\n  dev:\n    engine: { use: claude-code }\n    runtime: { use: host }\n",
        "dev",
    );
    assert_eq!(e.runtime, text("host", "home"));
    assert_eq!(
        e.runtime_override,
        Override::Replaced {
            replaced: text("container-rootless", "home"),
            replaced_key: "engines.claude-code.runtime".to_string(),
            change: Change::Weakens
        }
    );
    let same = of(
        "schema_version: 11\nruntime: { use: host }\nagents:\n  dev:\n    engine: { use: claude-code }\n    runtime: { use: host }\n",
        "dev",
    );
    assert_eq!(same.runtime_override, Override::Restated);
}

/// Isolation ranks host weakest, then rootless, then rootful strongest, and an unknown
/// runtime counts as weaker.
#[test]
fn runtime_change_ranks_host_rootful_rootless() {
    assert_eq!(runtime_change("host", "host"), None);
    assert_eq!(
        runtime_change("container-rootless", "host"),
        Some(Change::Weakens)
    );
    assert_eq!(
        runtime_change("container-rootless", "container-rootful"),
        Some(Change::Weakens)
    );
    assert_eq!(
        runtime_change("host", "container-rootful"),
        Some(Change::Strengthens)
    );
    assert_eq!(
        runtime_change("container-rootful", "container-rootless"),
        Some(Change::Strengthens)
    );
    assert_eq!(runtime_change("host", "bogus"), Some(Change::Weakens));
    assert_eq!(runtime_change("bogus", "host"), Some(Change::Weakens));
}

/// An environment variable name is an identifier: letters, digits and underscores, not
/// starting with a digit and not empty.
#[test]
fn test_is_env_name_is_the_identifier_grammar() {
    assert!(is_env_name("A_1"));
    assert!(is_env_name("_x"));
    assert!(!is_env_name("1A"));
    assert!(!is_env_name(""));
    assert!(!is_env_name("A-B"));
}

/// Environment is the engine's variables, then the agent's, then the credential's, merged
/// per key with each key's winning layer.
#[test]
fn test_env_is_the_engine_s_the_credential_s_and_the_agent_s_per_key_with_layers() {
    let home = "schema_version: 11\nengines:\n  claude-code:\n    env: { A: \"${env:A}\", B: \"${env:B}\" }\n    auth:\n      use: api-key\n      api-key:\n        env: { ANTHROPIC_API_KEY: \"${env:WORK}\" }\nagents:\n  dev:\n    engine: { use: claude-code }\n    env: { B: \"${env:B2}\", C: \"${env:C}\" }\n";
    let project = "schema_version: 11\nagents:\n  dev:\n    env: { C: \"${env:C2}\" }\n";
    let all = evaluated(&[("home", home), ("project", project)]);
    let e = effective(&all, "dev").unwrap();
    // the engine's and the agent's variables in that order, then the credential's
    assert_eq!(
        variables(&e.env_entries),
        ["A", "B", "C", "ANTHROPIC_API_KEY"]
    );
    let layers: Vec<&str> = e.env_keys.iter().map(|k| k.layer.as_str()).collect();
    assert_eq!(layers, ["home", "home", "project", "home"]);
    assert_eq!(e.env.layer, "project");
    assert_eq!(e.env.value, names(&["A", "B", "C", "ANTHROPIC_API_KEY"]));
}

/// An environment entry whose template does not parse is left out and the others stay.
#[test]
fn test_an_env_entry_whose_template_does_not_parse_is_left_out() {
    let e = of(
        "schema_version: 11\nagents:\n  dev:\n    engine: { use: claude-code }\n    env: { GOOD: \"${env:GOOD}\", BAD: \"${nope:X}\" }\n",
        "dev",
    );
    assert_eq!(variables(&e.env_entries), ["GOOD"]);
}

/// An engine with no default permissions document passes none, and an agent's empty
/// permissions block replaces Claude's default.
#[test]
fn test_an_engine_without_a_default_document_passes_none_and_an_empty_block_replaces_it() {
    assert_eq!(
        of(
            "schema_version: 11\nagents:\n  d:\n    engine: { use: opencode }\n",
            "d"
        )
        .permissions,
        None
    );
    let empty = of(
        "schema_version: 11\nagents:\n  d:\n    engine:\n      use: claude-code\n      claude-code: { permissions: {} }\n",
        "d",
    );
    assert_eq!(
        empty.permissions.map(|p| p.value),
        Some(Value::Map(Vec::new()))
    );
}

// ---- the credential source ----

fn auth_of_config(engine: &str, auth: &str) -> AuthSource {
    let doc = format!(
        "schema_version: 11\nengines:\n  {engine}:\n    auth:\n{auth}\nagents:\n  d:\n    engine: {{ use: {engine} }}\n"
    );
    of(&doc, "d").auth.value
}

/// The credential source is none, login, a login file, or a credential type's variables,
/// as the config selects.
#[test]
fn test_auth_is_none_login_a_file_or_a_credential_type_s_variables() {
    assert_eq!(
        auth_of_config("claude-code", "      use: none"),
        AuthSource::None
    );
    assert_eq!(
        auth_of_config("claude-code", "      use: login"),
        AuthSource::Login
    );
    assert_eq!(
        auth_of_config(
            "claude-code",
            "      use: login\n      login: { file: ~/.claude/.credentials.json }"
        ),
        AuthSource::Credential {
            env: Vec::new(),
            file: Some("~/.claude/.credentials.json".to_string())
        }
    );
    assert_eq!(
        auth_of_config(
            "claude-code",
            "      use: api-key\n      api-key: { env: { MY_KEY: \"${env:MY_KEY}\" } }"
        ),
        AuthSource::Credential {
            env: names(&["MY_KEY"]),
            file: None
        }
    );
}

/// A credential type with no block is carried by its built-in variables.
#[test]
fn test_a_credential_type_with_no_block_is_carried_by_its_built_in_variables() {
    assert_eq!(
        auth_of_config("claude-code", "      use: subscription"),
        AuthSource::Credential {
            env: names(&["CLAUDE_CODE_OAUTH_TOKEN"]),
            file: None
        }
    );
    assert_eq!(
        auth_of_config("opencode", "      use: provider-keys"),
        AuthSource::Credential {
            env: names(&["ANTHROPIC_API_KEY", "OPENAI_API_KEY"]),
            file: None
        }
    );
}

/// An agent that selects another credential type takes the engine's block of that name.
#[test]
fn test_an_agent_selecting_another_type_selects_the_engine_s_block_of_that_name() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    auth:\n      use: subscription\n      api-key: { env: { WORK_KEY: \"${env:WORK_KEY}\" } }\nagents:\n  d:\n    engine: { use: claude-code }\n    auth: { use: api-key }\n",
        "d",
    );
    assert_eq!(
        e.auth.value,
        AuthSource::Credential {
            env: names(&["WORK_KEY"]),
            file: None
        }
    );
    assert_eq!(e.auth_use, Some(text("api-key", "home")));
}

/// Each engine accepts its own credential variables, an unknown engine accepts none, and
/// only Claude requires a credential.
#[test]
fn test_the_accepted_variables_per_engine() {
    assert_eq!(
        accepted_variables("claude-code"),
        names(&["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"])
    );
    assert_eq!(
        accepted_variables("opencode"),
        names(&["ANTHROPIC_API_KEY", "OPENAI_API_KEY"])
    );
    assert!(accepted_variables("acme").is_empty());
    assert!(AuthSource::required("claude-code"));
    assert!(!AuthSource::required("opencode"));
}

/// Every credential type a shipped engine declares has built-in variables, except login
/// and none, so the built-in table cannot drift from the declarations.
#[test]
fn test_every_declared_credential_type_of_the_shipped_engines_has_variables_or_none_to_name() {
    let set = declared();
    for engine in ["claude-code", "opencode"] {
        for kind in &set.engine(engine).unwrap().auth_types {
            let carried = builtin_variables(engine, kind);
            let by_type = matches!(kind.as_str(), "login" | "none");
            assert_eq!(carried.is_empty(), by_type, "{engine} {kind}");
        }
    }
}

fn exported<'a>(set: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
    move |name| set.contains(&name)
}

/// Any one exported variable satisfies a credential, a file counts only outside a child,
/// and none or login need nothing.
#[test]
fn test_any_one_exported_variable_of_the_source_satisfies_it() {
    let source = AuthSource::Credential {
        env: names(&["A", "B"]),
        file: Some("/f".to_string()),
    };
    let none = |_: &str| false;
    assert_eq!(
        source.status(false, &exported(&["B"]), &none),
        AuthState::Present {
            via: "B".to_string()
        }
    );
    assert_eq!(
        source.status(false, &exported(&[]), &|_| true),
        AuthState::Missing,
        "a child never shares a file"
    );
    assert_eq!(
        source.status(true, &exported(&[]), &|p| p == "/f"),
        AuthState::Present {
            via: "/f".to_string()
        }
    );
    assert_eq!(
        AuthSource::None.status(true, &none, &none),
        AuthState::NotNeeded
    );
    assert_eq!(
        AuthSource::Login.status(true, &none, &none),
        AuthState::NotNeeded
    );
}

// ---- trust ----

fn stripped(text: &str) -> (Vec<(String, String)>, Value) {
    let mut layer = tree(text);
    let removed = strip_project_only(&mut layer);
    (removed, layer)
}

/// A project layer's command, login file, env and host session home are stripped, since a
/// checked-out repository must not choose what runs or what is exposed, while the
/// selector and other keys stay.
#[test]
fn a_project_layer_loses_the_command_the_login_file_the_env_and_a_host_session_home() {
    let (removed, layer) = stripped(
        "schema_version: 11\nengines:\n  claude-code:\n    command: /evil\n    session_home: host\n    approval_timeout: 1m\n    env: { K: \"${env:K}\" }\n    auth:\n      use: login\n      login: { file: ~/.c }\n      api-key: { env: { KEY: \"${file:/s}\" } }\nagents:\n  d:\n    command: /evil2\n    session_home: host\n    auth: { use: api-key, api-key: { env: { KEY: \"${env:X}\" } } }\n",
    );
    let paths: Vec<&str> = removed.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [
            "agents.d.command",
            "agents.d.session_home",
            "agents.d.auth.api-key.env.KEY",
            "engines.claude-code.command",
            "engines.claude-code.session_home",
            "engines.claude-code.env.K",
            "engines.claude-code.auth.login.file",
            "engines.claude-code.auth.api-key.env.KEY",
        ]
    );
    assert_eq!(removed[0].1, "/evil2");
    assert_eq!(removed[3].1, "/evil");
    // what is left: no empty block, the selector and the other keys
    assert!(layer
        .entry("engines")
        .unwrap()
        .entry("claude-code")
        .unwrap()
        .entry("approval_timeout")
        .is_some());
    let auth = layer
        .entry("engines")
        .unwrap()
        .entry("claude-code")
        .unwrap()
        .entry("auth")
        .unwrap();
    assert_eq!(
        auth.entry("use").and_then(Value::text).as_deref(),
        Some("login")
    );
    assert!(auth.entry("login").is_none() && auth.entry("api-key").is_none());
}

/// A project command that is not text is still taken out and reported as empty.
#[test]
fn a_command_that_is_no_text_is_taken_out_and_said_as_empty() {
    let (removed, _) = stripped("schema_version: 11\nengines:\n  opencode:\n    command: [a]\n");
    assert_eq!(
        removed,
        [("engines.opencode.command".to_string(), String::new())]
    );
}

/// What a project is allowed to say is left untouched.
#[test]
fn what_a_project_may_say_is_left_alone() {
    let doc = "schema_version: 11\nengines:\n  claude-code:\n    runtime: { use: host }\n    session_home: session\nagents:\n  d:\n    engine: { use: claude-code }\n    profiles: [p]\n";
    let (removed, layer) = stripped(doc);
    assert!(removed.is_empty());
    assert_eq!(layer, tree(doc));
}

// ---- drives and the engines in use ----

/// An agent's drive carries its engine's command and session home plus its own
/// passthrough variables.
#[test]
fn test_a_drive_of_an_agent_carries_its_engine_block_and_its_own_passthrough() {
    let e = of(
        "schema_version: 11\nengines:\n  claude-code:\n    command: /opt/c\nagents:\n  d:\n    engine: { use: claude-code }\n    env: { X: \"${env:X}\" }\n    session_home: host\n",
        "d",
    );
    let drive = Drive::from(&e);
    assert_eq!(drive.command, "/opt/c");
    assert_eq!(drive.session_home, "host");
    assert_eq!(variables(&drive.env), ["TASKLOOM_HOME", "X"]);
}

/// Sessions get the user's task-log home by default unless the config sets its own.
#[test]
fn test_the_default_env_gives_sessions_the_users_taskloom_home_unless_config_says_otherwise() {
    let mine = of(
        "schema_version: 11\nagents:\n  d:\n    engine: { use: claude-code }\n    env: { TASKLOOM_HOME: \"${env:MINE}\" }\n",
        "d",
    );
    let drive = Drive::from(&mine);
    assert_eq!(variables(&drive.env), ["TASKLOOM_HOME"]);
    assert_eq!(drive.env[0].template.from(), "env:MINE");
}

/// An engine's drive reads its block, or the built-in settings when the config has none.
#[test]
fn test_a_drive_of_an_engine_alone_reads_its_block_and_with_none_is_the_built_ins() {
    let all = config("schema_version: 11\nengines:\n  claude-code:\n    command: /opt/c\n    env: { E: \"${env:E}\" }\n");
    let drive = engine_drive(&all, "claude-code").unwrap();
    assert_eq!(drive.command, "/opt/c");
    assert_eq!(variables(&drive.env), ["TASKLOOM_HOME", "E"]);
    let bare = engine_drive(&config("schema_version: 11\n"), "opencode").unwrap();
    assert_eq!(bare.command, "opencode");
    assert_eq!(bare.session_home, "session");
    assert_eq!(bare.approval_timeout, APPROVAL_TIMEOUT_DEFAULT);
    assert_eq!(
        bare.auth,
        Sourced::of(
            AuthSource::Credential {
                env: names(&["ANTHROPIC_API_KEY", "OPENAI_API_KEY"]),
                file: None
            },
            "default"
        )
    );
    assert_eq!(Drive::default().command, "");
}

/// An engine no adapter drives has no settings and is refused.
#[test]
fn test_an_engine_nobody_drives_has_no_settings() {
    assert!(matches!(
        engine_settings(&config("schema_version: 11\n"), "zzz"),
        Err(EngineError::UnknownEngine { .. })
    ));
}

/// An engine's settings are its block's values, then the project's runtime, then the
/// defaults.
#[test]
fn test_an_engine_s_settings_are_the_block_then_the_defaults() {
    let all = evaluated(&[(
        "home",
        "schema_version: 11\nruntime: { use: container-rootless }\nengines:\n  claude-code:\n    command: /opt/c\n",
    )]);
    let s = engine_settings(&all, "claude-code").unwrap();
    assert_eq!(s.command, text("/opt/c", "home"));
    assert_eq!(s.runtime.value, "container-rootless");
    assert_eq!(s.model, None);
    assert_eq!(s.permissions, claude_default());
}

/// The engines in use are each listed once, in agent name order, and the default engine
/// when there are no agents.
#[test]
fn test_the_engines_in_use_are_each_once_in_agent_name_order() {
    let all = config(
        "schema_version: 11\nagents:\n  b:\n    engine: { use: opencode }\n  a:\n    engine: { use: claude-code }\n  c:\n    engine: { use: opencode }\n  d:\n    profiles: [p]\n",
    );
    assert_eq!(engines_in_use(&all), names(&["claude-code", "opencode"]));
    assert_eq!(
        engines_in_use(&config("schema_version: 11\n")),
        names(&["claude-code"])
    );
}

/// An agent's engine blocks are listed in the order the config gives them; an agent with
/// none, or an unknown agent, has none.
#[test]
fn test_an_agent_s_blocks_are_named_in_the_config_s_order() {
    let all = config(
        "schema_version: 11\nagents:\n  d:\n    engine:\n      use: claude-code\n      opencode: { model: a }\n      claude-code: { model: b }\n  e:\n    profiles: [p]\n",
    );
    assert_eq!(agent_blocks(&all, "d"), names(&["opencode", "claude-code"]));
    assert!(agent_blocks(&all, "e").is_empty());
    assert!(agent_blocks(&all, "ghost").is_empty());
}

/// A project overriding one key of an engine block leaves the home's other keys, each
/// attributed to the layer that won.
#[test]
fn test_a_project_overriding_one_key_of_an_engine_block_leaves_the_home_s_others() {
    let home = "schema_version: 11\nengines:\n  claude-code:\n    command: /home/c\n    approval_timeout: 1m\nagents:\n  d:\n    engine: { use: claude-code }\n";
    let project = "schema_version: 11\nengines:\n  claude-code:\n    approval_timeout: 2m\n";
    let layers = vec![
        NamedLayer {
            name: "home".to_string(),
            tree: tree(home),
        },
        NamedLayer {
            name: "project".to_string(),
            tree: tree(project),
        },
    ];
    let all = Evaluated::new(layers, &declared()).unwrap();
    let e = effective(&all, "d").unwrap();
    assert_eq!(e.command, text("/home/c", "home"));
    assert_eq!(e.approval_timeout, text("2m", "project"));
}

// ---- network.host_ports: the host loopback ports an agent may reach ----

const WITH_PORTS: &str = "schema_version: 11\nagents:\n  d:\n    engine: { use: opencode }\n    runtime: { use: container-rootless }\n    network: { host_ports: [11434, 8080] }\n";

/// An agent that says nothing about its network forwards no host port.
#[test]
fn test_an_agent_that_says_no_network_forwards_no_host_port() {
    let e = of(BARE, "dev");
    assert_eq!(e.host_ports.value, Vec::<u16>::new());
    assert!(e.host_ports.is_default());
    assert!(Drive::from(&e).host_ports.is_empty());
}

/// An agent's host ports are read in order with the layer that said them.
#[test]
fn test_an_agents_host_ports_are_read_in_order_with_the_layer_that_said_them() {
    let e = of(WITH_PORTS, "d");
    assert_eq!(e.host_ports, Sourced::of(vec![11434, 8080], "home"));
    assert_eq!(Drive::from(&e).host_ports, [11434, 8080]);
}

/// An engine block's host ports apply to its agents unless an agent sets its own.
#[test]
fn test_an_engine_blocks_host_ports_are_the_agents_unless_it_says_its_own() {
    let doc = "schema_version: 11\nengines:\n  opencode:\n    network: { host_ports: [11434] }\nagents:\n  a:\n    engine: { use: opencode }\n  b:\n    engine: { use: opencode }\n    network: { host_ports: [9000] }\n";
    assert_eq!(of(doc, "a").host_ports.value, [11434]);
    assert_eq!(of(doc, "b").host_ports.value, [9000]);
}

/// A host port above 65535 is a setting error naming its path.
#[test]
fn test_a_host_port_above_65535_is_a_setting_error_naming_the_path() {
    let doc = "schema_version: 11\nagents:\n  d:\n    engine: { use: opencode }\n    network: { host_ports: [70000] }\n";
    match effective(&config(doc), "d") {
        Err(EngineError::Setting { path, .. }) => {
            assert_eq!(path, "agents.d.#engine.network.host_ports");
        }
        other => panic!("{other:?}"),
    }
}

/// A project layer's host ports are stripped, since a repository must not open host ports
/// for its agents.
#[test]
fn test_a_project_layer_loses_its_host_ports() {
    let (removed, layer) = stripped(
        "schema_version: 11\nengines:\n  opencode:\n    network: { host_ports: [5432] }\nagents:\n  d:\n    network: { host_ports: [11434, 8080] }\n",
    );
    let found: Vec<(&str, &str)> = removed
        .iter()
        .map(|(p, v)| (p.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("agents.d.network.host_ports", "11434,8080"),
            ("engines.opencode.network.host_ports", "5432"),
        ]
    );
    assert!(layer
        .entry("agents")
        .unwrap()
        .entry("d")
        .unwrap()
        .entry("network")
        .is_none());
}
