//! The config schema (`resources/schema/input/config-schema.json` at
//! 860336c4e) as the load words it, on the cases the Go acceptance and
//! `configload` tests refuse: the messages are Go's.

use super::*;

fn parse(text: &str) -> Value {
    crate::config::fixture::tree(text)
}

fn texts(doc: &str) -> Vec<String> {
    validate(&parse(doc))
        .iter()
        .map(|v| v.text("config.yaml"))
        .collect()
}

/// A config that uses every key of the schema correctly has no violation, so the
/// validator never refuses a correct file.
#[test]
fn test_a_config_using_every_key_correctly_has_no_violation() {
    let doc = "schema_version: 8\neditor:\n  command: vim\n  args: [-u, NONE]\nconfig:\n  content_form: original\n  statusline: none\nsync:\n  on_run: none\nworkspace: worktree\nruntime:\n  use: host\ndelegation:\n  concurrency: 3\n  depth: 2\n  idle_timeout: 5m\nshell_timeout:\n  default: 30s\n  max: 1h\noutput:\n  dir: /var/out\ncompanions:\n  acme:\n    state: enabled\n  beta:\n    state: disabled\nui:\n  prefix_key: ctrl-b\n  list_window: 7d\nsession_reap_age: 30d\nsession_purge_age: 90d\nsession_transcript_retention: 365d\nsession_idle_close: 48h\nsession_idle_close_orphan: 12h\nsession_idle_close_primary: off\nchild_retry_give_up: 90m\nnon_tty_format: json\nagents:\n  dev:\n    engine:\n      use: claude-code\n      claude-code:\n        model: opus\n        effort: low\n        permissions:\n          defaultMode: plan\n    profiles: [p1]\n    runtime:\n      use: host\n    driving: oneshot\n    env: {ALPHA: '${env:ALPHA}'}\ndefault_agent: dev\nengines:\n  claude-code:\n    auth:\n      use: login\n";
    assert_eq!(texts(doc), Vec::<String>::new());
}

/// An unknown top-level key is named with the list of keys there are, and the profiles,
/// mcp and agent-turn-cap blocks the schema does not describe are refused the same way.
#[test]
fn test_an_unknown_top_level_key_is_named_with_the_keys_there_are() {
    assert_eq!(
        texts("schema_version: 8\nzzz: 1\n"),
        ["unknown key `zzz` in config.yaml: ctxloom does not know it (known keys at the top level: agents, child_retry_give_up, companions, config, daemon, default_agent, delegation, editor, engines, infrastructure, isolation, non_tty_format, output, runtime, schema_version, session_idle_close, session_idle_close_orphan, session_idle_close_primary, session_purge_age, session_reap_age, session_transcript_retention, shell_timeout, sync, ui, workspace)"]
    );
    // The inline profiles block, the native mcp block and the retired turn cap
    // are keys the schema does not describe.
    for key in ["profiles", "mcp", "agent_turn_cap"] {
        let said = texts(&format!("schema_version: 8\n{key}:\n  x: 1\n"));
        assert!(
            said[0].starts_with(&format!("unknown key `{key}` in config.yaml")),
            "{said:?}"
        );
    }
}

/// An unknown nested key is named by its dotted path with the keys legal at that place.
#[test]
fn test_an_unknown_nested_key_is_named_by_its_path_and_where_it_would_be_legal() {
    assert_eq!(
        texts("schema_version: 8\nagents:\n  developer:\n    profiles: [dev]\n    sandbox: login\n"),
        ["unknown key `agents.developer.sandbox` in config.yaml: ctxloom does not know it (known keys at `agents.developer`: approval_timeout, auth, command, description, driving, engine, env, may_delegate, network, profiles, roots, runtime, session_home, surfaces)"]
    );
}

/// A value the schema refuses (enum, minimum, pattern) is worded exactly as the original
/// implementation worded it.
#[test]
fn test_a_value_the_schema_refuses_is_worded_as_go_words_it() {
    assert_eq!(
        texts("schema_version: 8\nruntime:\n  use: laptop\n"),
        ["config.yaml: `runtime.use` breaks the schema: value must be one of \"host\", \"container-rootless\", \"container-rootful\""]
    );
    assert_eq!(
        texts("schema_version: 8\ndelegation:\n  concurrency: 0\n"),
        ["config.yaml: `delegation.concurrency` breaks the schema: must be >= 1 but found 0"]
    );
    assert_eq!(
        texts("schema_version: 8\nui:\n  prefix_key: xx\n"),
        ["config.yaml: `ui.prefix_key` breaks the schema: does not match pattern '^ctrl[-+].$'"]
    );
    assert_eq!(
        texts("schema_version: 8\nsession_reap_age: soon\n"),
        ["config.yaml: `session_reap_age` breaks the schema: does not match pattern '^[0-9]+(d|w|h|m|s)$'"]
    );
}

/// A value of the wrong shape says what it holds and what was expected, and shape faults
/// are told apart from value faults.
#[test]
fn test_a_value_of_the_wrong_shape_says_what_it_holds_and_what_was_expected() {
    assert_eq!(
        texts("schema_version: 8\ndelegation:\n  concurrency: abc\n"),
        ["config.yaml: `delegation.concurrency` holds a string, expected integer"]
    );
    assert_eq!(
        texts("schema_version: 8\nconfig:\n  content_form: [distilled]\n"),
        ["config.yaml: `config.content_form` holds a array, expected string"]
    );
    assert_eq!(
        texts("schema_version: 8\neditor:\n  args: x\n"),
        ["config.yaml: `editor.args` holds a string, expected array"]
    );
    assert_eq!(
        texts("schema_version: 9\ncompanions: foo\n"),
        ["config.yaml: `companions` holds a string, expected object"]
    );
    assert_eq!(
        texts("schema_version: 8\nagents:\n  d:\n    profiles: dev\n"),
        ["config.yaml: `agents.d.profiles` holds a string, expected array"]
    );
    assert_eq!(
        texts("schema_version: 8\nagents: [x]\n"),
        ["config.yaml: `agents` holds a array, expected object"]
    );
    assert!(validate(&parse("schema_version: 8\nagents: [x]\n"))[0].is_shape());
    assert!(!validate(&parse("schema_version: 8\nruntime:\n  use: laptop\n"))[0].is_shape());
}

/// The retired flat `isolation_*` keys are unknown, the image base now lives under the
/// container variants of `runtime`, and the `isolation` section still exists for its
/// home-only members.
#[test]
fn no_flat_isolation_key_is_accepted_and_isolation_base_is_accepted_under_the_section() {
    for key in [
        "isolation_base",
        "isolation_images",
        "isolation_devcontainer_service",
        "isolation_engines",
        "isolation_memory_limit",
        "isolation_pids_limit",
    ] {
        let said = texts(&format!("schema_version: 8\n{key}: x\n"));
        assert!(
            said[0].starts_with(&format!("unknown key `{key}` in config.yaml")),
            "{key}: {said:?}"
        );
    }
    // the image base moved under the container variants of `runtime` (generation 11)
    assert_eq!(
        texts("schema_version: 11\nruntime:\n  container-rootless:\n    base: { use: devcontainer }\n"),
        Vec::<String>::new()
    );
    assert!(
        texts("schema_version: 11\nisolation:\n  base: devcontainer\n")[0]
            .starts_with("unknown key `isolation.base`")
    );
    assert!(SECTIONS.contains(&"isolation"));
    assert!(!SECTIONS.contains(&"isolation_base"));
    let said = texts("schema_version: 8\nisolation:\n  bse: x\n");
    assert!(
        said[0].starts_with("unknown key `isolation.bse` in config.yaml"),
        "{said:?}"
    );
    assert!(!texts("schema_version: 8\nisolation:\n  base: ''\n").is_empty());
}

/// Durations, ages and the list window take the shapes the schema gives them, and other
/// text is refused.
#[test]
fn test_durations_ages_and_limits_take_the_shapes_the_schema_gives_them() {
    assert!(texts("delegation:\n  idle_timeout: 1h30m\n").is_empty());
    assert!(texts("delegation:\n  idle_timeout: 1.5h\n").is_empty());
    assert_eq!(texts("delegation:\n  idle_timeout: soon\n").len(), 1);
    assert!(texts("ui:\n  list_window: all\n").is_empty());
    assert!(texts("ui:\n  list_window: 0\n").is_empty());
    assert!(texts("ui:\n  list_window: 12h\n").is_empty());
    assert_eq!(texts("ui:\n  list_window: lots\n").len(), 1);
    assert!(texts("non_tty_format: json\n").is_empty());
    assert!(texts("non_tty_format: text\n").is_empty());
    assert_eq!(texts("non_tty_format: pdf\n").len(), 1);
}

/// An integer equal to its schema minimum is legal.
#[test]
fn test_an_integer_equal_to_its_minimum_is_legal() {
    assert!(texts("schema_version: 8\ndelegation:\n  concurrency: 1\n  depth: 1\n").is_empty());
}

/// Output formats that were dropped (yaml, toml, markdown) are refused as a non-tty
/// format; only json and text remain.
#[test]
fn test_a_dropped_output_format_is_not_a_non_tty_format() {
    for dropped in ["yaml", "toml", "markdown"] {
        assert_eq!(
            texts(&format!("non_tty_format: {dropped}\n")).len(),
            1,
            "{dropped} is dropped"
        );
    }
}

/// A path is known when the schema describes it, and a label under a free-form map is
/// free.
#[test]
fn test_known_paths() {
    let p = |s: &str| s.split('.').map(ToString::to_string).collect::<Vec<_>>();
    assert!(known_path(&p("editor.command")));
    assert!(known_path(&p("engines.claude-code.session_home")));
    assert!(known_path(&p("agents.MyCoder.runtime.use")));
    assert!(known_path(&p(
        "agents.anything.engine.claude-code.permissions.mode"
    )));
    assert!(known_path(&p("default_agent")));
    assert!(!known_path(&p("nonsense.x")));
    assert!(!known_path(&p("editor.nope")));
}

/// An override value is checked against the schema at its own path.
#[test]
fn test_an_override_value_is_checked_at_its_path() {
    let p = |s: &str| s.split('.').map(ToString::to_string).collect::<Vec<_>>();
    assert!(validate_at(&p("runtime.use"), &Value::Str("host".into())).is_ok());
    let err = validate_at(&p("runtime.use"), &Value::Str("laptop".into())).expect_err("laptop");
    assert!(err.contains("value must be one of"), "{err}");
    assert!(validate_at(&p("delegation.concurrency"), &Value::Str("0".into())).is_err());
    assert!(validate_at(&p("companions.acme.state"), &Value::Str("disabled".into())).is_ok());
    assert!(validate_at(&p("companions.acme.state"), &Value::Str("off".into())).is_err());
    assert!(validate_at(&p("companions"), &Value::Seq(vec![Value::Str("a".into())])).is_err());
}

/// The sections list names the top-level keys in the order `config show` names them, and
/// no longer holds `permissions`.
#[test]
fn test_the_sections_are_the_top_level_keys_in_go_s_order() {
    assert_eq!(SECTIONS[0], "schema_version");
    assert_eq!(SECTIONS[1], "engines");
    // Owner ruling 134: `permissions` is no longer a section.
    assert_eq!(SECTIONS.len(), 20);
    assert_eq!(SECTIONS[19], "non_tty_format");
    assert!(SECTIONS.contains(&"infrastructure"));
    assert!(!SECTIONS.contains(&"permissions"));
}

/// Each string pattern of the schema (prefix key, list window, age) accepts its good
/// values and refuses its bad ones.
#[test]
fn test_each_string_pattern_accepts_and_refuses() {
    let cases: [(Pat, &[&str], &[&str]); 4] = [
        (
            Pat::PrefixKey,
            &["ctrl-b", "ctrl+x"],
            &["xxxx-b", "ctrlxb", "ctrl-bb", "ctrl-", "ctrl-\n", "Ctrl-b"],
        ),
        (
            Pat::ListWindow,
            &["all", "0", "12h", "1d", "3w"],
            &["none", "00", "h", "12", "1y"],
        ),
        (
            Pat::Age,
            &["1d", "30m", "9s", "12w", "5h"],
            &["d", "12", "12x", "", "1.5d"],
        ),
        (
            Pat::IdlePeriod,
            &["off", "48h", "30d", "1w", "90s"],
            &["0s", "00d", "none", "Off", "12", "1.5d", ""],
        ),
    ];
    for (pat, good, bad) in cases {
        for s in good {
            assert!(pat.matches(s), "{pat:?} accepts {s:?}");
        }
        for s in bad {
            assert!(!pat.matches(s), "{pat:?} refuses {s:?}");
        }
    }
}

/// The schema describes exactly the paths it lists, including per-engine agent blocks,
/// and none of the retired ones.
#[test]
fn test_the_schema_describes_exactly_the_paths_it_lists() {
    let path = |p: &[&str]| -> Vec<String> { p.iter().map(ToString::to_string).collect() };
    for known in [
        &["companions", "acme", "state"][..],
        &["editor", "command"],
        &["engines", "claude-code", "session_home"],
        &["agents", "dev", "session_home"],
        &["engines", "opencode", "env", "0"],
        &["agents", "dev", "env", "0"],
        &["agents", "dev", "engine", "claude-code", "model"],
        &["agents", "dev", "engine", "opencode", "permissions", "mode"],
    ] {
        assert!(known_path(&path(known)), "{known:?}");
    }
    for unknown in [
        &["companions", "acme", "x"][..],
        &["companions", "acme", "command", "0"],
        &["editor", "bogus"],
        &["agents", "dev", "nope"],
        &["engines", "claude-code", "model"],
        &["agents", "dev", "model"],
        &["agents", "dev", "effort"],
        &["agents", "dev", "permissions", "claude-code", "mode"],
        &["agents", "dev", "engines", "claude-code", "runtime"],
    ] {
        assert!(!known_path(&path(unknown)), "{unknown:?}");
    }
}

/// A scalar reads as a number, boolean or string by what it looks like, with only
/// lowercase `true` and `false` booleans.
#[test]
fn test_a_scalar_reads_as_the_type_the_validator_names() {
    for (text, kind) in [
        ("1", "number"),
        ("-1", "number"),
        ("1.5", "number"),
        ("1e3", "number"),
        (".5", "number"),
        ("true", "boolean"),
        ("false", "boolean"),
        ("True", "string"),
        ("abc", "string"),
        ("NaN", "string"),
        ("inf", "string"),
    ] {
        assert_eq!(type_of_scalar(text), kind, "{text}");
    }
}

/// A companion is registered by name with an enabled or disabled state word; a command
/// key or a name list is refused.
#[test]
fn test_a_companion_is_registered_by_name_with_a_state_word() {
    assert_eq!(
        texts("schema_version: 9\ncompanions:\n  acme: {}\n  beta:\n    state: disabled\n  gamma:\n    state: enabled\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        texts("schema_version: 9\ncompanions:\n  acme:\n    state: off\n"),
        ["config.yaml: `companions.acme.state` breaks the schema: value must be one of \"enabled\", \"disabled\""]
    );
    assert_eq!(
        texts("schema_version: 9\ncompanions:\n  acme:\n    command: [acme-bin]\n"),
        ["unknown key `companions.acme.command` in config.yaml: ctxloom does not know it (known keys at `companions.acme`: state)"]
    );
    assert_eq!(
        texts("schema_version: 9\ncompanions: [acme]\n"),
        ["config.yaml: `companions` holds a array, expected object"]
    );
}

// ---- RED (awaiting review): the engines schema, owner rulings 40-44 ----

const ENGINES_DOC: &str = "schema_version: 9\nengines:\n  claude-code:\n    command: claude\n    session_home: session\n    auth:\n      use: api-key\n      api-key:\n        env: {ANTHROPIC_API_KEY: '${env:ANTHROPIC_API_KEY}'}\n    runtime:\n      use: container-rootless\n    env: {HTTPS_PROXY: '${env:HTTPS_PROXY}'}\n  opencode:\n    auth:\n      use: none\nagents:\n  dev:\n    engine:\n      use: claude-code\n      claude-code:\n        model: haiku\n        effort: low\n        permissions:\n          mode: plan\n      opencode:\n        model: opencode/big-pickle\n    profiles: [p1]\n    runtime:\n      use: host\n    env: {ALPHA: '${env:ALPHA}'}\n";

/// The engines block and an agent's per-engine model and effort are legal.
#[test]
fn test_the_engines_block_and_an_agent_s_engine_model_and_effort_are_legal() {
    assert_eq!(texts(ENGINES_DOC), Vec::<String>::new());
}

/// Every credential form (none, login with a file, api-key, subscription) is legal, and a
/// bare word, list or empty or malformed block is refused.
#[test]
fn test_every_auth_form_is_legal_and_no_other_is() {
    for auth in [
        "{use: none}",
        "{use: login, login: {file: /x}}",
        "{use: api-key, api-key: {env: {A: '${env:A}'}}}",
        "{use: subscription, subscription: {env: {T: '${file:/t}'}}, api-key: {env: {K: '${env:K}'}}}",
    ] {
        let doc = format!("schema_version: 11\nengines:\n  claude-code:\n    auth: {auth}\n");
        assert_eq!(texts(&doc), Vec::<String>::new(), "{auth}");
    }
    for auth in [
        "sso",
        "[A]",
        "{use: ''}",
        "{use: x, x: {env: 7}}",
        "{use: x, x: {file: ''}}",
    ] {
        let doc = format!("schema_version: 11\nengines:\n  claude-code:\n    auth: {auth}\n");
        assert!(!texts(&doc).is_empty(), "{auth} was accepted");
    }
}

/// An engine block is judged under any engine name, since adapters declare the engines,
/// and an unknown key inside it is refused.
#[test]
fn test_an_engine_block_is_judged_under_any_name_and_a_stranger_key_in_it_is_refused() {
    assert_eq!(
        texts("schema_version: 11\nengines:\n  gpt-9:\n    command: x\n"),
        Vec::<String>::new()
    );
    let said = texts("schema_version: 11\nengines:\n  gpt-9:\n    comand: x\n");
    assert!(
        said[0].starts_with("unknown key `engines.gpt-9.comand`"),
        "{said:?}"
    );
}

/// An engine block refuses a bad session home, runtime, empty command and bad environment
/// name.
#[test]
fn test_the_engine_block_refuses_values_the_schema_does_not_give() {
    for (key, value) in [
        ("session_home", "elsewhere"),
        ("runtime", "{use: vm}"),
        ("command", "''"),
    ] {
        let doc = format!("schema_version: 9\nengines:\n  claude-code:\n    {key}: {value}\n");
        assert_eq!(texts(&doc).len(), 1, "{key}: {value}: {:?}", texts(&doc));
    }
    let said = texts("schema_version: 9\nengines:\n  claude-code:\n    env: {\"A=b\": x}\n");
    assert_eq!(said.len(), 1, "{said:?}");
}

/// An agent's session home takes the same words as the engine block's, and no others.
#[test]
fn test_an_agent_s_session_home_takes_the_engine_block_s_words() {
    for word in ["session", "host"] {
        let doc = format!("schema_version: 9\nagents:\n  dev:\n    session_home: {word}\n");
        assert_eq!(texts(&doc), Vec::<String>::new(), "{word}");
    }
    let said = texts("schema_version: 9\nagents:\n  dev:\n    session_home: elsewhere\n");
    assert_eq!(said.len(), 1, "{said:?}");
}

/// An agent may say what it is for in a non-empty description; an empty one says nothing
/// and is refused.
#[test]
fn test_an_agent_may_say_what_it_is_for_in_a_non_empty_description() {
    let said = texts("schema_version: 10\nagents:\n  dev:\n    description: Implements Rust changes test-first\n");
    assert_eq!(said, Vec::<String>::new());
    let empty = texts("schema_version: 10\nagents:\n  dev:\n    description: ''\n");
    assert_eq!(empty.len(), 1, "{empty:?}");
}

/// Model, effort and permissions belong to the agent, so they are unknown keys in an
/// engine block.
#[test]
fn test_model_effort_and_permissions_are_not_engine_block_keys() {
    for key in ["model", "effort", "permissions"] {
        let said = texts(&format!(
            "schema_version: 9\nengines:\n  claude-code:\n    {key}: x\n"
        ));
        assert!(
            said.iter()
                .any(|s| s.starts_with(&format!("unknown key `engines.claude-code.{key}`"))),
            "{key}: {said:?}"
        );
    }
}

/// The retired `llm` block, `llm` label and `engine_home` are refused as ordinary unknown
/// keys, with no alias.
#[test]
fn test_the_retired_llm_block_and_label_and_engine_home_are_unknown_keys() {
    let said = texts("schema_version: 9\nllm:\n  configs:\n    big:\n      type: claude-code\n");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("unknown key `llm` in config.yaml"),
        "{said:?}"
    );
    let said = texts("schema_version: 9\nagents:\n  dev:\n    llm: big\n");
    assert!(
        said[0].starts_with("unknown key `agents.dev.llm`"),
        "{said:?}"
    );
    let said = texts("schema_version: 9\nagents:\n  dev:\n    engine_home: session\n");
    assert!(
        said[0].starts_with("unknown key `agents.dev.engine_home`"),
        "{said:?}"
    );
}

/// The old top-level `auth` key is an ordinary unknown key, with no alias.
#[test]
fn test_the_top_level_auth_key_is_an_unknown_key() {
    let said = texts("schema_version: 9\nauth: token\n");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("unknown key `auth` in config.yaml"),
        "{said:?}"
    );
    assert!(
        !said[0].contains(" auth,") && !said[0].ends_with(" auth)"),
        "{said:?}"
    );
}

/// `env_host` is an unknown key of an agent and of an engine block, since no mode passes
/// the whole host environment.
#[test]
fn test_env_host_is_an_unknown_key_of_an_agent_and_of_an_engine_block() {
    let agent =
        texts("schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    env_host: true\n");
    assert!(
        agent
            .iter()
            .any(|s| s.starts_with("unknown key `agents.dev.env_host`")),
        "{agent:?}"
    );
    let engine = texts("schema_version: 9\nengines:\n  claude-code:\n    env_host: false\n");
    assert!(
        engine
            .iter()
            .any(|s| s.starts_with("unknown key `engines.claude-code.env_host`")),
        "{engine:?}"
    );
}

/// An array's items are addressed by index alone.
#[test]
fn test_only_an_index_names_an_array_s_item() {
    let at = |tail: &str| {
        node_at(&[
            "agents".to_string(),
            "dev".to_string(),
            "profiles".to_string(),
            tail.to_string(),
        ])
    };
    assert!(at("0").is_some());
    assert!(at("first").is_none());
}

/// An agent's flat `model`, `effort` and engine-keyed `permissions` are unknown keys,
/// since they live in the per-engine block.
#[test]
fn test_an_agent_s_flat_model_effort_and_engine_keyed_permissions_are_unknown_keys() {
    for (doc, key) in [
        ("agents:\n  dev:\n    model: haiku\n", "agents.dev.model"),
        ("agents:\n  dev:\n    effort: low\n", "agents.dev.effort"),
        (
            "agents:\n  dev:\n    permissions:\n      claude-code:\n        mode: plan\n",
            // Ruling 134: the agent has no `permissions` at all now.
            "agents.dev.permissions",
        ),
    ] {
        let said = texts(&format!("schema_version: 9\n{doc}"));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with(&format!("unknown key `{key}` in config.yaml")),
            "{said:?}"
        );
    }
}

/// The engine-neutral posture keys are unknown at the project level and on an agent.
#[test]
fn test_the_engine_neutral_posture_is_an_unknown_key_at_the_project_and_on_an_agent() {
    for key in [
        "approver: human",
        "approval_timeout: 90s",
        "sandbox: full",
        "network: open",
    ] {
        for (doc, path) in [
            (format!("permissions:\n  {key}\n"), "permissions"),
            (
                format!("agents:\n  dev:\n    permissions:\n      {key}\n"),
                "agents.dev.permissions",
            ),
        ] {
            let said = texts(&format!("schema_version: 9\n{doc}"));
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(
                said[0].starts_with(&format!("unknown key `{path}` in config.yaml")),
                "{said:?}"
            );
        }
    }
}

/// An agent's engine permissions are the engine's own document: any keys, values and
/// depth are taken and nothing inside is checked.
#[test]
fn test_an_agent_s_engine_permissions_take_any_document() {
    for engine in ["claude-code", "opencode"] {
        let doc = format!(
            "schema_version: 11\nagents:\n  dev:\n    engine:\n      {engine}:\n        permissions:\n          defaultMode: anything\n          mode: plan\n          allow: [Read, \"Bash(git *)\"]\n          nested:\n            deep:\n              - x: 1\n          flag: true\n          n: 7\n"
        );
        assert_eq!(texts(&doc), Vec::<String>::new(), "{engine}");
    }
}

/// An agent's engine block holds only model, effort and permissions, and an empty model
/// or empty engine selector is refused.
#[test]
fn test_an_agent_s_engine_block_holds_model_effort_and_permissions() {
    let said = texts("schema_version: 11\nagents:\n  dev:\n    engine:\n      claude-code:\n        runtime: host\n");
    assert!(
        said[0].starts_with("unknown key `agents.dev.engine.claude-code.runtime`"),
        "{said:?}"
    );
    let said = texts("schema_version: 11\nagents:\n  dev:\n    engine:\n      claude-code:\n        model: \"\"\n");
    assert_eq!(said.len(), 1, "an empty model is refused: {said:?}");
    assert!(texts("schema_version: 11\nagents:\n  dev:\n    engine: { use: '' }\n").len() == 1);
}

/// An agent may say every key an engine block says, so any engine key is overridable by
/// an agent.
#[test]
fn test_an_agent_may_say_every_key_an_engine_block_says() {
    let doc = "schema_version: 11\nagents:\n  dev:\n    command: mine\n    session_home: host\n    approval_timeout: 30s\n    runtime: { use: host }\n    env: { A: '${env:A}' }\n    auth: { use: login, login: { file: /f } }\n";
    assert_eq!(texts(doc), Vec::<String>::new());
}

/// A container variant's base is a selector over ctxloom, devcontainer or an image with
/// its reference; any other form is refused.
#[test]
fn test_a_container_variant_s_base_is_a_selector_over_ctxloom_devcontainer_and_image() {
    for base in [
        "{ use: ctxloom }",
        "{ use: devcontainer }",
        "{ use: image, image: { ref: registry.example/a:1 } }",
    ] {
        let doc = format!("schema_version: 11\nruntime:\n  container-rootful:\n    base: {base}\n");
        assert_eq!(texts(&doc), Vec::<String>::new(), "{base}");
    }
    for base in [
        "{ use: floppy }",
        "{ use: image, image: { ref: '' } }",
        "ctxloom",
    ] {
        let doc = format!("schema_version: 11\nruntime:\n  container-rootful:\n    base: {base}\n");
        assert!(!texts(&doc).is_empty(), "{base} was accepted");
    }
}

/// The retired boolean keys and the old output key are unknown keys with no alias, and
/// unknown members of the config, sync and output sections list their known keys.
#[test]
fn test_the_retired_boolean_keys_and_output_dir_are_unknown_keys() {
    for (doc, key) in [
        ("config:\n  use_distilled: true\n", "config.use_distilled"),
        (
            "config:\n  silence_unsupported: true\n",
            "config.silence_unsupported",
        ),
        ("sync:\n  auto_sync: true\n", "sync.auto_sync"),
        ("output_dir: /var/out\n", "output_dir"),
    ] {
        let said = texts(&format!("schema_version: 9\n{doc}"));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with(&format!("unknown key `{key}` in config.yaml")),
            "{said:?}"
        );
    }
    assert_eq!(
        texts("schema_version: 9\nconfig:\n  zzz: 1\n")[0],
        "unknown key `config.zzz` in config.yaml: ctxloom does not know it (known keys at `config`: content_form, premised, statusline)"
    );
    assert_eq!(
        texts("schema_version: 9\nsync:\n  zzz: 1\n")[0],
        "unknown key `sync.zzz` in config.yaml: ctxloom does not know it (known keys at `sync`: on_run)"
    );
    assert_eq!(
        texts("schema_version: 9\noutput:\n  zzz: 1\n")[0],
        "unknown key `output.zzz` in config.yaml: ctxloom does not know it (known keys at `output`: dir)"
    );
}

/// Each former boolean is now a word key that takes only its words, and `true` or `false`
/// is refused with the list of words.
#[test]
fn test_each_former_boolean_takes_only_its_words() {
    for (key, words, refused) in [
        (
            "config.content_form",
            "\"distilled\", \"original\"",
            "false",
        ),
        ("config.statusline", "\"ctxloom\", \"none\"", "true"),
        // Owner ruling of 2026-11-12: a new word key, never a boolean.
        ("config.premised", "\"on-demand\", \"always\"", "true"),
        ("sync.on_run", "\"none\", \"missing\"", "true"),
    ] {
        let doc = |value: &str| {
            let mut text = String::from("schema_version: 9\n");
            let parts: Vec<&str> = key.split('.').collect();
            for (depth, part) in parts.iter().enumerate() {
                text.push_str(&"  ".repeat(depth));
                text.push_str(part);
                text.push(':');
                if depth + 1 == parts.len() {
                    text.push_str(&format!(" {value}\n"));
                } else {
                    text.push('\n');
                }
            }
            text
        };
        for word in words.split(", ") {
            assert_eq!(
                texts(&doc(word.trim_matches('"'))),
                Vec::<String>::new(),
                "{key}: {word}"
            );
        }
        assert_eq!(
            texts(&doc(refused)),
            [format!(
                "config.yaml: `{key}` breaks the schema: value must be one of {words}"
            )]
        );
    }
}

/// `output.dir` is a non-empty path, absolute or relative to the project root.
#[test]
fn test_output_dir_is_a_non_empty_path() {
    for dir in ["ctxloom/", "/var/out", "docs/sessions"] {
        assert_eq!(
            texts(&format!("schema_version: 9\noutput:\n  dir: {dir}\n")),
            Vec::<String>::new()
        );
    }
    assert_eq!(
        texts("schema_version: 9\noutput:\n  dir: \"\"\n"),
        ["config.yaml: `output.dir` breaks the schema: length must be >= 1, but got 0"]
    );
}

/// No key of the schema is typed boolean, so a value reading `true` at a string key is a
/// string.
#[test]
fn test_no_key_of_the_schema_is_a_boolean() {
    for path in [
        "config.content_form",
        "config.statusline",
        "config.premised",
        "sync.on_run",
        "output.dir",
    ] {
        let path: Vec<String> = path.split('.').map(String::from).collect();
        assert_eq!(scalar_kind(&path), ScalarKind::Str, "{path:?}");
    }
}

/// Home-only keys are taken out of a project layer and named, and a section left empty
/// goes with them; nothing else is touched.
#[test]
fn test_home_only_keys_are_taken_out_of_a_layer() {
    let mut layer =
        parse("schema_version: 9\ndaemon:\n  drain_timeout: 5m\nsync:\n  on_run: none\n");
    assert_eq!(take_home_only(&mut layer), ["daemon.drain_timeout"]);
    assert_eq!(layer, parse("schema_version: 9\nsync:\n  on_run: none\n"));
    let mut kept = parse("daemon:\n  drain_timeout: now\n  other: x\n");
    assert_eq!(take_home_only(&mut kept), ["daemon.drain_timeout"]);
    assert_eq!(kept, parse("daemon:\n  other: x\n"));
    let mut none = parse("daemon:\n  other: x\nworkspace: none\n");
    assert!(take_home_only(&mut none).is_empty());
    assert_eq!(none, parse("daemon:\n  other: x\nworkspace: none\n"));
}

/// Owner, 2026-12-10: `daemon.broker` is the word `on` or `off`, and the
/// home config's alone (taken out of a project layer).
#[test]
fn test_the_broker_switch_is_on_or_off_said_by_the_home_config_alone() {
    for good in ["on", "off"] {
        let doc = parse(&format!("daemon:\n  broker: {good}\n"));
        assert!(validate(&doc).is_empty(), "{good}");
    }
    for bad in ["maybe", "true", "1"] {
        let doc = parse(&format!("daemon:\n  broker: {bad}\n"));
        assert!(!validate(&doc).is_empty(), "{bad}");
    }
    let mut layer = parse("daemon:\n  broker: on\n  drain_timeout: 5m\n");
    assert_eq!(
        take_home_only(&mut layer),
        ["daemon.drain_timeout", "daemon.broker"]
    );
    assert_eq!(layer, parse("{}"));
}

/// `daemon.scope` is `on` or `off`; `daemon.engine_memory_max` and `daemon.engine_swap_max` are a systemd size (digits and at most one of K M G T P E) or `none`; all three are the home config's alone, since a checked-out repository must not lift its own cap.
#[test]
fn test_the_scope_and_engine_cap_keys_are_words_said_by_the_home_config_alone() {
    for good in ["on", "off"] {
        assert!(
            validate(&parse(&format!("daemon:\n  scope: {good}\n"))).is_empty(),
            "{good}"
        );
    }
    for bad in ["maybe", "true", "1"] {
        assert!(
            !validate(&parse(&format!("daemon:\n  scope: {bad}\n"))).is_empty(),
            "{bad}"
        );
    }
    for key in ["engine_memory_max", "engine_swap_max"] {
        for good in ["8G", "512M", "16", "none", "2T"] {
            let doc = parse(&format!("daemon:\n  {key}: {good}\n"));
            assert!(validate(&doc).is_empty(), "{key} {good}");
        }
        for bad in ["lots", "8GB", "1.5G", "-1", "G", "off"] {
            let doc = parse(&format!("daemon:\n  {key}: {bad}\n"));
            assert_eq!(validate(&doc).len(), 1, "{key} {bad}");
        }
    }
    let mut layer = parse(
        "daemon:\n  scope: off\n  engine_memory_max: 12G\n  engine_swap_max: none\nworkspace: none\n",
    );
    assert_eq!(
        take_home_only(&mut layer),
        [
            "daemon.scope",
            "daemon.engine_memory_max",
            "daemon.engine_swap_max"
        ]
    );
    assert_eq!(layer, parse("workspace: none\n"));
}

/// The daemon drain timeout is a span or `now`, and is the home config's alone.
#[test]
fn test_the_drain_timeout_is_a_span_said_by_the_home_config_alone() {
    for good in ["5m", "1h30m", "90s", "0s", "now", "500ms", "1.5h", "2 days"] {
        let doc = parse(&format!("daemon:\n  drain_timeout: {good}\n"));
        assert!(validate(&doc).is_empty(), "{good}");
    }
    for bad in ["soon", "5", "0", "-1m", "true", "1.5d", ".5h", "1y"] {
        let doc = parse(&format!("daemon:\n  drain_timeout: {bad}\n"));
        assert_eq!(validate(&doc).len(), 1, "{bad}");
    }
    assert_eq!(validate(&parse("daemon:\n  other: 5m\n")).len(), 1);
    let mut layer = parse("daemon:\n  drain_timeout: 2m\nworkspace: none\n");
    assert_eq!(take_home_only(&mut layer), ["daemon.drain_timeout"]);
    assert_eq!(layer, parse("workspace: none\n"));
}

/// An engine's approval timeout is a span or `now` and may be said in a project layer; an
/// agent may override it too.
#[test]
fn test_an_engines_approval_timeout_is_a_span_or_now() {
    for good in ["5m", "1h", "90s", "2s", "0s", "now", "500ms"] {
        for engine in ["claude-code", "opencode"] {
            let doc = parse(&format!(
                "engines:\n  {engine}:\n    approval_timeout: {good}\n"
            ));
            assert!(validate(&doc).is_empty(), "{engine} {good}");
        }
    }
    for bad in ["soon", "300", "0", "-1m", "true", "1.5d", "\"\""] {
        let doc = parse(&format!(
            "engines:\n  claude-code:\n    approval_timeout: {bad}\n"
        ));
        assert_eq!(validate(&doc).len(), 1, "{bad}");
    }
    let mut layer = parse("engines:\n  claude-code:\n    approval_timeout: 2s\n");
    assert!(take_home_only(&mut layer).is_empty());
    // An agent's binding has no such key (ruling 134's `approval_timeout`
    // under `permissions` is gone; this one is the engine's).
    // ... and since 2026-12-06 an agent may override every engine key, this one too.
    let agent = parse("agents:\n  a:\n    approval_timeout: 5m\n");
    assert!(validate(&agent).is_empty());
}

/// An env mapping of templates, with env, file and ctxloom references and defaults, has
/// no violation.
#[test]
fn test_an_env_mapping_of_templates_has_no_violation() {
    let doc = "schema_version: 10\nengines:\n  claude-code:\n    env:\n      ANTHROPIC_API_KEY: \"${env:MY_KEY}\"\n      TEAM_MODE: strict\n      DATA: \"${ctxloom:user_home}/.x\"\n      SECRET: \"${dotenv:SECRET}\"\n      PROXY: \"http://${env:H:-localhost}:80\"\nagents:\n  dev:\n    env:\n      ALPHA: \"${env:ALPHA}\"\n";
    assert_eq!(texts(doc), Vec::<String>::new());
}

/// An env written as a name list is refused at the current schema, naming its path.
#[test]
fn test_an_env_list_is_refused_at_schema_10() {
    let said = texts("schema_version: 10\nengines:\n  claude-code:\n    env: [HTTPS_PROXY]\n");
    assert!(
        said.iter().any(|s| s.contains("engines.claude-code.env")),
        "{said:?}"
    );
}

/// An env key that collides with the run's own variables is refused.
#[test]
fn test_an_env_key_of_the_runs_own_names_is_refused() {
    let said = texts("schema_version: 10\nengines:\n  opencode:\n    env:\n      CTXLOOM_RUN: x\n");
    assert!(
        said.iter()
            .any(|s| s.contains("engines.opencode.env.CTXLOOM_RUN")),
        "{said:?}"
    );
}

/// An unknown `ctxloom:` value in an env template is refused.
#[test]
fn test_an_unknown_ctxloom_value_in_a_template_is_refused() {
    let said = texts(
        "schema_version: 10\nengines:\n  opencode:\n    env:\n      X: \"${ctxloom:nope}\"\n",
    );
    assert!(said.iter().any(|s| s.contains("nope")), "{said:?}");
}

/// A literal in env that looks like a secret is found by its path while references and
/// plain settings are not.
#[test]
fn test_a_literal_that_looks_like_a_secret_is_found_and_a_reference_is_not() {
    let doc = parse("engines:\n  claude-code:\n    env:\n      KEY: sk-ant-oat01-Zx9Qw3Lm7Rt2Vb5Nc8Hd1Kf4Gj6\n      TEAM_MODE: strict\n      VIA: \"${env:MY_KEY}\"\nagents:\n  dev:\n    env:\n      TOKEN: Zx9Qw3Lm7Rt2Vb5Nc8Hd1Kf4Gj6Pq0Sy\n"); // gitleaks:allow
    assert_eq!(
        secret_literals(&doc),
        ["engines.claude-code.env.KEY", "agents.dev.env.TOKEN"]
    );
    assert!(secret_literals(&parse("agents:\n  dev:\n    engine: claude-code\n")).is_empty());
}

/// Infrastructure names an agent for each of ctxloom's own functions.
#[test]
fn test_infrastructure_names_an_agent_per_function() {
    let doc = "schema_version: 10\ninfrastructure:\n  titling: titler\n  distilling: distiller\n";
    assert_eq!(texts(doc), Vec::<String>::new());
}

/// An unknown infrastructure function is refused with the functions there are.
#[test]
fn test_an_unknown_infrastructure_function_is_refused_naming_the_functions_there_are() {
    assert_eq!(
        texts("schema_version: 10\ninfrastructure:\n  summarising: x\n"),
        ["unknown key `infrastructure.summarising` in config.yaml: ctxloom does not know it (known keys at `infrastructure`: distilling, titling)"]
    );
}

/// An infrastructure function's agent name must not be empty.
#[test]
fn test_an_infrastructure_agent_name_must_not_be_empty() {
    assert_eq!(
        texts("schema_version: 10\ninfrastructure:\n  titling: ''\n").len(),
        1
    );
}

// S3 (design r11 4.6): the `isolation` section's home-only members. `projects`
// holds, per project id, a list of directory maps; `wsl_distro` is a machine
// fact. Both are the home config's alone.
const MAPS_DOC: &str = "isolation:\n  wsl_distro: Ubuntu\n  projects:\n    swift-brook:\n      maps:\n        - host: ~/data\n          to: /data\n          access: rw\n          ctxloom_home: as-is\n        - host: /srv/shared\n";

/// Isolation project maps with a host, target, access and home view are accepted.
#[test]
fn test_the_isolation_projects_maps_have_a_shape_the_schema_accepts() {
    assert_eq!(texts(MAPS_DOC), Vec::<String>::new());
}

/// A map with no host, a relative path, a bad access word or an unknown member is
/// refused, naming the dotted path.
#[test]
fn test_a_map_with_a_bad_shape_names_the_dotted_path() {
    let bad = |map: &str| {
        texts(&format!(
            "isolation:\n  projects:\n    p:\n      maps:\n        - {map}\n"
        ))
    };
    assert_eq!(bad("to: /data").len(), 1, "a map with no host");
    assert_eq!(bad("{host: data}").len(), 1, "a relative host");
    assert_eq!(bad("{host: /d, to: data}").len(), 1, "a relative to");
    assert_eq!(
        bad("{host: /d, access: write}").len(),
        1,
        "an access outside the two words"
    );
    assert_eq!(
        bad("{host: /d, access: true}").len(),
        1,
        "a boolean is no access"
    );
    assert_eq!(bad("{host: /d, ctxloom_home: maybe}").len(), 1);
    assert_eq!(bad("{host: /d, colour: red}").len(), 1, "an unknown member");
    let said = bad("{host: /d, access: write}");
    assert!(
        said[0].contains("isolation.projects.p.maps.0.access"),
        "{said:?}"
    );
}

/// The home-only table names its seven keys, each with a reason and advice, and
/// `isolation.base` is not among them.
#[test]
fn test_the_home_only_table_names_seven_keys_each_with_reason_and_advice() {
    let pairs: Vec<(&str, &str)> = HOME_ONLY.iter().map(|e| (e.section, e.key)).collect();
    assert_eq!(
        pairs,
        [
            ("daemon", "drain_timeout"),
            ("daemon", "broker"),
            ("daemon", "scope"),
            ("daemon", "engine_memory_max"),
            ("daemon", "engine_swap_max"),
            ("isolation", "projects"),
            ("isolation", "wsl_distro"),
        ]
    );
    for entry in HOME_ONLY {
        assert!(
            !entry.reason.is_empty() && !entry.advice.is_empty(),
            "{}",
            entry.key
        );
    }
    let found = home_only_at("isolation.projects").expect("an entry");
    assert!(found.advice.contains("<home>/config.yaml") || found.advice.contains("config.yaml"));
    assert!(home_only_at("isolation.base").is_none());
}

/// A project layer loses the home-only isolation keys and keeps `base`.
#[test]
fn test_a_project_layer_loses_the_isolation_home_only_keys_and_keeps_base() {
    let mut layer = parse(
        "isolation:\n  base: ctxloom\n  wsl_distro: Ubuntu\n  projects:\n    p:\n      maps: []\n",
    );
    assert_eq!(
        take_home_only(&mut layer),
        ["isolation.projects", "isolation.wsl_distro"]
    );
    assert_eq!(layer, parse("isolation:\n  base: ctxloom\n"));
}

/// A bare `~` host reads as null and is refused, while a quoted `'~'` names the user's
/// home.
#[test]
fn test_a_bare_tilde_host_is_null_and_refused_while_a_quoted_one_stands() {
    let doc = |host: &str| {
        format!("isolation:\n  projects:\n    p:\n      maps:\n        - host: {host}\n")
    };
    assert_eq!(texts(&doc("'~'")), Vec::<String>::new());
    assert!(!texts(&doc("~")).is_empty());
}

/// A map's host is a path in any host's form (unix, home, Windows drive, UNC); a bare
/// drive or relative path is refused.
#[test]
fn test_a_map_host_is_a_path_in_any_hosts_form() {
    let doc = |host: &str| {
        format!("isolation:\n  projects:\n    p:\n      maps:\n        - host: '{host}'\n")
    };
    for ok in ["/x", "~/x", "C:\\x", "C:/x", "\\\\server\\share"] {
        assert_eq!(texts(&doc(ok)), Vec::<String>::new(), "{ok}");
    }
    for bad in ["C:", "relative/x", "1:\\x"] {
        assert!(!texts(&doc(bad)).is_empty(), "{bad}");
    }
}
