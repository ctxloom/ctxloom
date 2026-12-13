//! The configuration's typed reading and the steps of loading it.

use ctxloom_ports::Source;

use library::config::evaluated::{Evaluated, NamedLayer};
use library::config::schema::Violation;
use ply::path;
use tidemark_files::{Loader as _, Value};

use super::{reduced_when_unreadable, Config};

fn tree(text: &str) -> Value {
    tidemark_yaml::Yaml::default()
        .read(&mut text.as_bytes())
        .expect("a document")
        .tree()
        .clone()
}

fn evaluated(text: &str) -> Evaluated {
    let layer = NamedLayer {
        name: "home".to_string(),
        tree: tree(text),
    };
    Evaluated::new(vec![layer], &crate::fakes::declared()).expect("a config")
}

fn config(text: &str) -> Config {
    Config {
        evaluated: evaluated(text),
        raw: evaluated(text),
        source: Source::Project,
        held_back: Vec::new(),
    }
}

/// Owner ruling 2026-12-01: a function of ctxloom's own runs the agent the
/// infrastructure map names for it; a function with no key is off.
#[test]
fn test_an_infrastructure_function_is_the_agent_named_for_it() {
    use super::Function;
    let c = config("infrastructure:\n  titling: small\n  distilling: strong\n");
    assert_eq!(
        c.infrastructure(Function::Titling).as_deref(),
        Some("small")
    );
    assert_eq!(
        c.infrastructure(Function::Distilling).as_deref(),
        Some("strong")
    );
}

/// A function of ctxloom's own with no entry in the infrastructure map, or no map at all, resolves to no agent and so stays off.
#[test]
fn test_an_infrastructure_function_with_no_key_is_off() {
    use super::Function;
    let c = config("infrastructure:\n  titling: small\n");
    assert_eq!(c.infrastructure(Function::Distilling), None);
    assert_eq!(
        config("editor:\n  command: vim\n").infrastructure(Function::Titling),
        None
    );
}

/// An agent's `description` is what the listing and the refusal of an unnamed
/// child launch say it is for; none written is empty.
#[test]
fn test_an_agent_row_carries_the_description_its_binding_says() {
    let c = config("agents:\n  dev:\n    description: Implements Rust changes\n  plain:\n    engine: { use: claude-code }\n");
    assert_eq!(
        c.agent("dev").unwrap().row().description,
        "Implements Rust changes"
    );
    assert_eq!(c.agent("plain").unwrap().row().description, "");
}

/// config.content_form (owner ruling 59): distilled unless it says original.
#[test]
fn test_distilled_forms_are_preferred_unless_the_content_form_is_original() {
    assert!(config("editor:\n  command: vim\n").prefers_distilled());
    assert!(config("config:\n  content_form: distilled\n").prefers_distilled());
    assert!(!config("config:\n  content_form: original\n").prefers_distilled());
}

/// config.statusline (ruling 59): ctxloom's unless it says none.
#[test]
fn test_ctxloom_manages_the_statusline_unless_it_says_none() {
    assert!(config("editor:\n  command: vim\n").statusline());
    assert!(config("config:\n  statusline: ctxloom\n").statusline());
    assert!(!config("config:\n  statusline: none\n").statusline());
}

/// sync.on_run (rulings 59, 60): a run installs what is missing unless it says
/// none.
#[test]
fn test_a_run_installs_missing_dependencies_unless_on_run_is_none() {
    use super::OnRun;
    assert_eq!(
        config("editor:\n  command: vim\n").sync_on_run(),
        OnRun::Missing
    );
    assert_eq!(
        config("sync:\n  on_run: missing\n").sync_on_run(),
        OnRun::Missing
    );
    assert_eq!(config("sync:\n  on_run: none\n").sync_on_run(), OnRun::None);
}

/// config.premised (owner ruling of 2026-11-12): a premised fragment waits
/// for its premise unless the config says it loads always.
#[test]
fn test_a_premised_fragment_loads_on_demand_unless_premised_says_always() {
    use library::compose::Premised;
    assert_eq!(
        config("editor:\n  command: vim\n").premised(),
        Premised::OnDemand
    );
    assert_eq!(
        config("config:\n  premised: on-demand\n").premised(),
        Premised::OnDemand
    );
    assert_eq!(
        config("config:\n  premised: always\n").premised(),
        Premised::Always
    );
}

/// daemon.drain_timeout (owner, 2026-11-15): the span it says, `now` none
/// at all; unsaid, none (the daemon's own default stands).
#[test]
fn test_the_drain_timeout_is_the_span_the_config_says() {
    use std::time::Duration;
    assert_eq!(config("editor:\n  command: vim\n").drain_timeout(), None);
    assert_eq!(
        config("daemon:\n  drain_timeout: 2m\n").drain_timeout(),
        Some(Duration::from_secs(120))
    );
    assert_eq!(
        config("daemon:\n  drain_timeout: now\n").drain_timeout(),
        Some(Duration::ZERO)
    );
    assert_eq!(
        config("daemon:\n  drain_timeout: soon\n").drain_timeout(),
        None
    );
}

/// daemon.broker (owner, 2026-12-10): the supervisor runs the broker only
/// where the home config says `on`; unsaid or `off`, it does not.
#[test]
fn test_the_broker_is_off_unless_the_config_says_on() {
    assert!(!config("editor:\n  command: vim\n").broker_on());
    assert!(!config("daemon:\n  broker: off\n").broker_on());
    assert!(config("daemon:\n  broker: on\n").broker_on());
    assert!(!config("daemon:\n  drain_timeout: 5m\n").broker_on());
}

/// output.dir (rulings 89, 106): `ctxloom/` unless it says otherwise, as it
/// was written (the project root it is relative to is the caller's).
#[test]
fn test_the_output_directory_is_ctxloom_unless_the_config_names_one() {
    assert_eq!(config("editor:\n  command: vim\n").output_dir(), "ctxloom/");
    assert_eq!(
        config("output:\n  dir: out/sessions\n").output_dir(),
        "out/sessions"
    );
    assert_eq!(
        config("output:\n  dir: /var/out\n").output_dir(),
        "/var/out"
    );
}

/// A config that fails to decode (a value of the wrong shape, in a layer or
/// after the overrides) is the defaults alone. Go parity, not a defect: Go's
/// Config.UnmarshalYAML (internal/core/config/config.go:449) returns the
/// decode error before fromDoc, so nothing of the document is applied, and
/// Builder.Decode (reading.go:64) only warns; an override's own key vanishes
/// with the rest.
#[test]
fn test_an_unreadable_shape_reduces_the_config_to_nothing() {
    let declared = crate::fakes::declared();
    let tree = |e: &Evaluated| e.said_tree().unwrap();
    let sound = evaluated("editor:\n  command: vim\n");
    assert_eq!(
        tree(&reduced_when_unreadable(sound.clone(), false, &declared).unwrap()),
        tree(&sound),
        "a sound config is kept"
    );
    assert_eq!(
        tree(&reduced_when_unreadable(sound, true, &declared).unwrap()),
        tidemark_files::Value::Map(Vec::new()),
        "a layer's shape failure reduces it"
    );
    let unsound = evaluated("companions: acme\n");
    assert_eq!(
        tree(&reduced_when_unreadable(unsound, false, &declared).unwrap()),
        tidemark_files::Value::Map(Vec::new()),
        "a merged shape failure reduces it"
    );
}

/// The default layer says the generation this build writes: an empty config
/// shows it, and a layer that says another is upcast to it.
#[test]
fn test_an_empty_config_carries_the_current_generation_from_the_default_layer() {
    let empty = Evaluated::new(Vec::new(), &crate::fakes::declared()).expect("a config");
    assert_eq!(
        empty
            .value_at(&path!("schema_version"))
            .and_then(|v| v.text())
            .as_deref(),
        Some("11")
    );
    assert_eq!(
        empty.top_layer(&path!("schema_version")).as_deref(),
        Some("default")
    );
}

// ---------------------------------------------------------------- characterization
//
// Pinned before the config intake may move (A0): what loading says of the
// overrides it was given, in which words, and which of them stop it.

mod loading {
    use super::super::load;
    use super::tree;
    use crate::error::Notice;
    use crate::fakes::Setup;
    use client_args::Flags;
    use ctxloom_ports::ConfigFiles;
    use ply::path;
    use tidemark_files::Value;

    const STAMPED: &str = "schema_version: 10\neditor:\n  command: vim\n";

    fn loaded(layers: &[&str], environ: &[(&str, &str)], flags: &Flags) -> (Value, Vec<String>) {
        let (_, mem) = Setup {
            layers,
            ..Setup::default()
        }
        .fixture();
        let environ: Vec<(String, String)> = environ
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut notices = Vec::new();
        let files: &dyn ConfigFiles = mem.as_ref();
        let config = load(
            files,
            &environ,
            flags,
            &crate::fakes::declared(),
            &mut notices,
        )
        .expect("loaded");
        let said = notices
            .into_iter()
            .map(|n| match n {
                Notice::Finding { text, remedy } => format!("{text} | {remedy}"),
                Notice::ConfigOverrideProblem { cause } => {
                    format!("config override: {cause} | ")
                }
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        (config.evaluated.said_tree().expect("a document"), said)
    }

    fn flags_with(sets: &[&str]) -> Flags {
        Flags {
            config_set: sets.iter().map(ToString::to_string).collect(),
            ..Flags::default()
        }
    }

    /// The configuration `layers` load to under `flags`, whatever was said.
    fn config_of(layers: &[&str], flags: &Flags) -> super::super::Config {
        let (_, mem) = Setup {
            layers,
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        load(
            files,
            &[],
            flags,
            &crate::fakes::declared(),
            &mut Vec::new(),
        )
        .expect("loaded")
    }

    const SECRET_ENV: &str = "schema_version: 10\nengines:\n  opencode:\n    env:\n      OPENCODE_API_KEY: sk-ant-oat01-Zx9Qw3Lm7Rt2Vb5Nc8Hd1Kf4Gj6\n"; // gitleaks:allow

    /// R-secrets-warn-only: a literal that looks like a secret in an `env` entry is said, by path
    /// alone, in the project's config as in the home's, and loaded as written: nothing refuses it.
    #[test]
    fn test_a_secret_looking_literal_is_said_in_the_project_and_the_home_and_never_refused() {
        for layers in [
            ["schema_version: 10\n", SECRET_ENV],
            [SECRET_ENV, "schema_version: 10\n"],
        ] {
            let (_, mem) = Setup {
                layers: &layers,
                ..Setup::default()
            }
            .fixture();
            let files: &dyn ConfigFiles = mem.as_ref();
            let mut notices = Vec::new();
            let loaded = load(
                files,
                &[],
                &Flags {
                    trusted: true,
                    ..Flags::default()
                },
                &crate::fakes::declared(),
                &mut notices,
            )
            .expect("a literal secret is a warning, never a refusal");
            let said: Vec<&Notice> = notices
                .iter()
                .filter(|n| matches!(n, Notice::EnvSecretLiteral { .. }))
                .collect();
            assert_eq!(said.len(), 1, "once: {notices:?}");
            assert!(
                matches!(said[0], Notice::EnvSecretLiteral { path, .. } if path == "engines.opencode.env.OPENCODE_API_KEY"),
                "{notices:?}"
            );
            assert!(!format!("{notices:?}").contains("Zx9Qw3Lm7")); // gitleaks:allow
            let drive = library::config::engines::engine_drive(&loaded.evaluated, "opencode")
                .expect("the engine's block");
            assert!(
                drive
                    .env
                    .iter()
                    .any(|entry| entry.variable == "OPENCODE_API_KEY"),
                "loaded as written"
            );
        }
    }

    /// The names claude governs, for a test: a PROJECT's config may not hand one on.
    fn declared_governing() -> library::config::declared::Declared {
        let mut declared = crate::fakes::declared();
        for engine in &mut declared.engines {
            if engine.name == "claude-code" {
                *engine = engine.clone().governing(&["CLAUDE_CODE_OAUTH_TOKEN"]);
            }
        }
        declared
    }

    const GOVERNED_ENV: &str = "schema_version: 10\nengines:\n  claude-code:\n    env:\n      CLAUDE_CODE_OAUTH_TOKEN: ${env:CLAUDE_CODE_OAUTH_TOKEN}\n      OTHER: ${env:OTHER}\n  opencode:\n    env:\n      CLAUDE_CODE_OAUTH_TOKEN: ${env:CLAUDE_CODE_OAUTH_TOKEN}\n";

    fn loaded_names(layers: &[&str], trusted: bool, engine: &str) -> (Vec<String>, Vec<Notice>) {
        let (_, mem) = Setup {
            layers,
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        let mut notices = Vec::new();
        let loaded = load(
            files,
            &[],
            &Flags {
                trusted,
                ..Flags::default()
            },
            &declared_governing(),
            &mut notices,
        )
        .expect("a governed name in a project is ignored and said, never a refusal");
        let drive = library::config::engines::engine_drive(&loaded.evaluated, engine)
            .expect("the engine's block");
        (
            drive.env.iter().map(|e| e.variable.clone()).collect(),
            notices,
        )
    }

    /// R-env-ref-policy: a governed variable (the engine's credential) in a PROJECT layer's `engines.<e>.env` is ignored, trusted or not, and said by path and name; the project's other entries and another engine's block stand.
    #[test]
    fn test_a_project_cannot_set_a_governed_variable_in_an_engines_env() {
        for trusted in [false, true] {
            let (names, notices) = loaded_names(
                &["schema_version: 10\n", GOVERNED_ENV],
                trusted,
                "claude-code",
            );
            let said: Vec<&Notice> = notices
                .iter()
                .filter(|n| matches!(n, Notice::GovernedEnvInProject { .. }))
                .collect();
            assert!(
                !names.contains(&"CLAUDE_CODE_OAUTH_TOKEN".to_string()),
                "{trusted}: {names:?}"
            );
            if trusted {
                assert!(names.contains(&"OTHER".to_string()), "{names:?}");
            }
            assert_eq!(said.len(), 1, "{trusted}: {notices:?}");
            assert!(
                matches!(said[0], Notice::GovernedEnvInProject { path, variable, .. }
                if path == "engines.claude-code.env.CLAUDE_CODE_OAUTH_TOKEN"
                    && variable == "CLAUDE_CODE_OAUTH_TOKEN")
            );
        }
        let (other, _) = loaded_names(&["schema_version: 10\n", GOVERNED_ENV], true, "opencode");
        assert!(
            other.contains(&"CLAUDE_CODE_OAUTH_TOKEN".to_string()),
            "a name governed for another engine is not this engine's to protect: {other:?}"
        );
    }

    /// The same entry in the HOME config is honoured, and nothing is said.
    #[test]
    fn test_the_home_config_may_set_a_governed_variable() {
        let (names, notices) =
            loaded_names(&[GOVERNED_ENV, "schema_version: 10\n"], true, "claude-code");
        assert!(
            names.contains(&"CLAUDE_CODE_OAUTH_TOKEN".to_string()),
            "{names:?}"
        );
        assert!(!notices
            .iter()
            .any(|n| matches!(n, Notice::GovernedEnvInProject { .. })));
    }

    /// An agent's `env` in a project is judged against every engine's governed names, for the agent's engine is settled later.
    #[test]
    fn test_a_project_agent_cannot_set_a_governed_variable_either() {
        let layer = "schema_version: 10\nagents:\n  dev:\n    env:\n      CLAUDE_CODE_OAUTH_TOKEN: ${env:CLAUDE_CODE_OAUTH_TOKEN}\n";
        let (_, notices) = loaded_names(&["schema_version: 10\n", layer], true, "claude-code");
        assert!(
            notices
                .iter()
                .any(|n| matches!(n, Notice::GovernedEnvInProject { path, .. }
            if path == "agents.dev.env.CLAUDE_CODE_OAUTH_TOKEN")),
            "{notices:?}"
        );
    }

    /// owner ruling 2026-11-17: `--raw` (GetConfig's SET) is what the layers
    /// set, home and project merged: no override, nothing filled in.
    #[test]
    fn test_raw_is_the_layers_merged_with_nothing_filled_in() {
        let config = config_of(
            &[
                "schema_version: 9\neditor:\n  command: vim\n",
                "schema_version: 9\noutput:\n  dir: notes/\n",
            ],
            &flags_with(&["sync.on_run=none"]),
        );
        let tidemark_files::Value::Map(set) = config.raw.said_tree().unwrap() else {
            panic!("not a mapping");
        };
        let keys: Vec<&str> = set.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["schema_version", "editor", "output"]);
        assert_eq!(
            config
                .raw
                .said_at(&path!("output"))
                .as_ref()
                .and_then(|o| o.entry("dir"))
                .and_then(Value::text)
                .as_deref(),
            Some("notes/")
        );
        assert!(config.evaluated.said_at(&path!("sync")).is_some());
    }

    /// spec: a one-off entry is `--config-set 'engines.<e>.env.NAME=${env:OTHER}'`;
    /// the variable keeps its case, and a template that does not parse is refused
    #[test]
    fn test_a_config_set_can_name_an_environment_entry_and_keeps_its_case() {
        let (value, said) = loaded(
            &[STAMPED],
            &[],
            &flags_with(&["engines.opencode.env.OPENCODE_API_KEY=${env:MY_OC_KEY}"]),
        );
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(
            value
                .entry("engines")
                .and_then(|e| e.entry("opencode"))
                .and_then(|e| e.entry("env"))
                .and_then(|e| e.entry("OPENCODE_API_KEY"))
                .and_then(Value::text)
                .as_deref(),
            Some("${env:MY_OC_KEY}")
        );
        let (code, violations) = refused_by(
            &[STAMPED],
            &flags_with(&["engines.opencode.env.OPENCODE_API_KEY=${env:"]),
        );
        assert_eq!(code, "library-application-config-breaks-schema");
        assert!(violations.contains("OPENCODE_API_KEY"), "{violations}");
    }

    /// A `--config-set` with an empty path or no `=` is reported as a finding, and the valid ones beside it still take effect.
    #[test]
    fn test_a_blank_config_set_is_said_and_the_rest_still_apply() {
        let (value, said) = loaded(
            &[STAMPED],
            &[],
            &flags_with(&["=blank", "editor.command=nano", "bare"]),
        );
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("ply-empty-override-path"), "{said:?}");
        assert!(said[1].contains("ply-not-an-override"), "{said:?}");
        assert_eq!(
            value
                .entry("editor")
                .and_then(|e| e.entry("command"))
                .and_then(Value::text)
                .as_deref(),
            Some("nano")
        );
    }

    const WITH_AGENTS: &str = "schema_version: 10\nagents:\n  small:\n    engine: opencode\n"; // an old shape, upcast on read

    /// An infrastructure function naming an agent that no layer declares is refused with a coded error that names the function and the agent.
    #[test]
    fn test_an_infrastructure_function_naming_an_undeclared_agent_is_refused_with_a_code() {
        use coded_diagnostic::Diagnostic as _;
        let (_, mem) = Setup {
            layers: &[&format!("{WITH_AGENTS}infrastructure:\n  titling: ghost\n")],
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        let error = load(
            files,
            &[],
            &Flags::default(),
            &crate::fakes::declared(),
            &mut Vec::new(),
        )
        .expect_err("refused");
        assert_eq!(
            error.code(),
            "library-application-infrastructure-agent-unknown"
        );
        let args: Vec<String> = error
            .args()
            .into_iter()
            .map(|(name, arg)| format!("{name}={arg:?}"))
            .collect();
        assert!(
            args.iter()
                .any(|a| a.starts_with("function=") && a.contains("titling")),
            "{args:?}"
        );
        assert!(
            args.iter()
                .any(|a| a.starts_with("agent=") && a.contains("ghost")),
            "{args:?}"
        );
    }

    /// The agent an infrastructure function names may be declared in a different layer than the function itself.
    #[test]
    fn test_an_infrastructure_agent_declared_in_another_layer_is_accepted() {
        let (value, _) = loaded(
            &[
                WITH_AGENTS,
                "schema_version: 10\ninfrastructure:\n  titling: small\n",
            ],
            &[],
            &Flags::default(),
        );
        assert_eq!(
            value
                .entry("infrastructure")
                .and_then(|i| i.entry("titling"))
                .and_then(Value::text)
                .as_deref(),
            Some("small")
        );
    }

    /// What loading `flags` over `layers` refused with, as its code and
    /// violations.
    fn refused_by(layers: &[&str], flags: &Flags) -> (String, String) {
        use coded_diagnostic::Diagnostic as _;
        let (_, mem) = Setup {
            layers,
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        let error = load(
            files,
            &[],
            flags,
            &crate::fakes::declared(),
            &mut Vec::new(),
        )
        .expect_err("refused");
        let violations = match &error {
            crate::error::AppError::ConfigUnknownKey { violations }
            | crate::error::AppError::ConfigBreaksSchema { violations } => violations.clone(),
            other => panic!("not a schema refusal: {other:?}"),
        };
        (error.code().to_string(), violations)
    }

    /// hand-test 2026-11-10: a `--config-set` the schema refuses is refused
    /// as a file saying it is, named `--config-set`; it only warned.
    #[test]
    fn test_a_config_set_of_an_unknown_key_is_refused_as_a_file_is() {
        let (code, violations) = refused_by(&[STAMPED], &flags_with(&["sync.auto_sync=true"]));
        assert_eq!(code, "library-application-config-unknown-key");
        assert!(
            violations.contains("[config] unknown key `sync.auto_sync` in --config-set"),
            "{violations}"
        );
    }

    /// A `--config-set` whose value breaks the schema is refused the way a config file saying it would be, naming `--config-set`.
    #[test]
    fn test_a_config_set_of_a_word_the_schema_refuses_is_refused_as_a_file_is() {
        let (code, violations) = refused_by(&[STAMPED], &flags_with(&["sync.on_run=true"]));
        assert_eq!(code, "library-application-config-breaks-schema");
        assert!(
            violations.contains("[config] --config-set: `sync.on_run` breaks the schema"),
            "{violations}"
        );
    }

    /// hand-test 2 2026-11-11: a refused `--config-set` was said twice, as a
    /// warning and again in the refusal; the refusal alone says it.
    #[test]
    fn test_a_refused_config_set_is_said_by_the_refusal_alone() {
        let (_, mem) = Setup {
            layers: &[STAMPED],
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        for set in ["sync.on_run=true", "nosuch=1"] {
            let mut notices = Vec::new();
            assert!(load(
                files,
                &[],
                &flags_with(&[set]),
                &crate::fakes::declared(),
                &mut notices
            )
            .is_err());
            assert!(notices.is_empty(), "{set}: {notices:?}");
        }
    }

    /// The Go-era `legacy.go` is no config key: any layer that says it is
    /// refused as an unknown key, never read and never dropped.
    #[test]
    fn test_legacy_go_is_an_unknown_key_in_any_layer() {
        let said = "schema_version: 9\nlegacy:\n  go: retired\n";
        for layers in [[STAMPED, said], [said, STAMPED]] {
            let (_, violations) = refused_by(&layers, &Flags::default());
            assert!(violations.contains("unknown key `legacy`"), "{violations}");
        }
    }

    /// S3, config: a project's layer may say `isolation.base` and no more of the
    /// section. `isolation.projects` is refused with ONE coded error naming the
    /// key and the project file, and never honoured.
    #[test]
    fn a_project_layer_isolation_projects_is_refused_with_the_coded_error_and_never_honoured() {
        use coded_diagnostic::Diagnostic as _;
        let project =
            "schema_version: 10\nisolation:\n  projects:\n    p:\n      maps:\n        - host: /\n";
        let (_, mem) = Setup {
            layers: &[STAMPED, project],
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        let error = load(
            files,
            &[],
            &Flags::default(),
            &crate::fakes::declared(),
            &mut Vec::new(),
        )
        .expect_err("refused");
        assert_eq!(
            error.code(),
            "library-config-home-only-key-in-project-layer"
        );
        let args = format!("{:?}", error.args());
        assert!(args.contains("isolation.projects"), "{args}");
        assert!(args.contains("/p/.ctxloom/"), "{args}");
        let degraded = Flags {
            degraded: true,
            ..Flags::default()
        };
        let (value, said) = loaded(&[STAMPED, project], &[], &degraded);
        assert_eq!(value.entry("isolation"), None, "never honoured");
        assert!(
            said.iter().any(|s| s.contains("isolation.projects")),
            "{said:?}"
        );
    }

    /// A project layer's old-shape `isolation.base` is still accepted and read as the container runtimes' `base`.
    #[test]
    fn a_project_layer_may_still_say_its_image_base() {
        // the old `isolation.base` is read as the container variants' `base`
        let project = "schema_version: 10\nisolation:\n  base: ctxloom\n";
        let (value, _) = loaded(&[STAMPED, project], &[], &Flags::default());
        assert_eq!(
            value
                .entry("runtime")
                .and_then(|r| r.entry("container-rootless"))
                .and_then(|r| r.entry("base"))
                .and_then(|b| b.entry("use"))
                .and_then(Value::text)
                .as_deref(),
            Some("ctxloom")
        );
    }

    /// `isolation.projects` is honoured in the home layer, the only layer allowed to say it.
    #[test]
    fn the_home_layer_may_say_isolation_projects() {
        let home = "schema_version: 10\nisolation:\n  wsl_distro: Ubuntu\n  projects:\n    p:\n      maps:\n        - host: /srv\n";
        let (value, _) = loaded(&[home, STAMPED], &[], &Flags::default());
        assert!(value
            .entry("isolation")
            .and_then(|i| i.entry("projects"))
            .is_some());
    }

    /// `--degraded` carries on past a refused `--config-set`, as past a file.
    #[test]
    fn test_degraded_carries_on_past_a_refused_config_set() {
        let flags = Flags {
            degraded: true,
            ..flags_with(&["sync.on_run=true"])
        };
        let (_, mem) = Setup {
            layers: &[STAMPED],
            ..Setup::default()
        }
        .fixture();
        let files: &dyn ConfigFiles = mem.as_ref();
        assert!(load(
            files,
            &[],
            &flags,
            &crate::fakes::declared(),
            &mut Vec::new()
        )
        .is_ok());
    }

    /// An environment override of an unknown key is reported as a finding yet still applied.
    #[test]
    fn test_an_unknown_override_is_said_as_a_finding_and_is_set_anyway() {
        let (value, said) = loaded(
            &[STAMPED],
            &[("CTXLOOM_CONFIG__NO__SUCH_KEY", "x"), ("HOME", "/h")],
            &Flags::default(),
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("unknown key `no`"), "{said:?}");
        assert!(value.entry("no").is_some(), "applied anyway");
    }

    /// An environment override whose value breaks the schema is reported but the config is kept with the value set.
    #[test]
    fn test_a_value_the_schema_refuses_is_said_and_the_config_is_not_dropped() {
        let (value, said) = loaded(
            &[STAMPED],
            &[("CTXLOOM_CONFIG__NON_TTY_FORMAT", "yaml")],
            &Flags::default(),
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("`non_tty_format` breaks the schema"),
            "{said:?}"
        );
        assert_eq!(
            value
                .entry("non_tty_format")
                .and_then(Value::text)
                .as_deref(),
            Some("yaml"),
            "set all the same"
        );
    }

    /// With no override the merged config is just the layers, upcast and stamped, and nothing is reported.
    #[test]
    fn test_no_override_leaves_the_layers_and_says_nothing() {
        let (value, said) = loaded(&[STAMPED], &[("HOME", "/h")], &Flags::default());
        assert!(said.is_empty());
        assert_eq!(
            value,
            tree("schema_version: 11\neditor:\n  command: vim\n"),
            "upcast and stamped"
        );
    }

    /// Precedence for one key is flag over environment over file layer.
    #[test]
    fn test_the_flag_beats_the_environment_beats_the_layers() {
        let (value, _) = loaded(
            &[STAMPED],
            &[("CTXLOOM_CONFIG__EDITOR__COMMAND", "emacs")],
            &Flags::default(),
        );
        let command = |v: &Value| {
            v.entry("editor")
                .and_then(|e| e.entry("command"))
                .and_then(Value::text)
                .as_deref()
                .map(ToString::to_string)
        };
        assert_eq!(command(&value).as_deref(), Some("emacs"));
        let (value, _) = loaded(
            &[STAMPED],
            &[("CTXLOOM_CONFIG__EDITOR__COMMAND", "emacs")],
            &flags_with(&["editor.command=nano"]),
        );
        assert_eq!(command(&value).as_deref(), Some("nano"));
    }
}

/// generation 9: a companion is registered by name, with its state (OD-9,
/// OD-10); a generation 8 list is migrated, each name enabled.
#[test]
fn test_companions_are_read_by_name_with_their_states() {
    use library::companion::State;
    let c = config("companions:\n  zed: {state: disabled}\n  acme: {state: enabled}\n  bare: {}\n");
    let all: Vec<(String, State, String)> = c
        .companions()
        .into_iter()
        .map(|r| (r.program(), r.state, r.name))
        .collect();
    assert_eq!(
        all,
        [
            (
                "ctxloom-companion-acme".to_string(),
                State::Enabled,
                "acme".to_string()
            ),
            (
                "ctxloom-companion-bare".to_string(),
                State::Enabled,
                "bare".to_string()
            ),
            (
                "ctxloom-companion-zed".to_string(),
                State::Disabled,
                "zed".to_string()
            ),
        ]
    );
    assert!(config("editor:\n  command: vim\n").companions().is_empty());
}

/// Ruling 67, 139: each engine block is one line in flow form, and says
/// whether it holds the engine's own permissions document.
#[test]
fn test_each_engine_block_is_a_line_that_says_whether_it_holds_permissions() {
    let agent = super::Agent::of(
        "a",
        &tree("engine:\n  use: claude-code\n  opencode:\n    model: m\n  claude-code:\n    permissions:\n      defaultMode: plan\n"),
    );
    assert_eq!(
        agent.row().engine_lines,
        [
            crate::EngineLine {
                engine: "claude-code".to_string(),
                line: "engine.claude-code: {permissions: {defaultMode: plan}}".to_string(),
                permissions: true,
            },
            crate::EngineLine {
                engine: "opencode".to_string(),
                line: "engine.opencode: {model: m}".to_string(),
                permissions: false,
            },
        ]
    );
    let bare = super::Agent::of("a", &tree("engine:\n  use: claude-code\n"));
    assert!(bare.row().engine_lines.is_empty());
}

/// The refusal is an unknown key's when its FIRST violation is one, by the
/// violation's kind and never by its text: a file named like the words of
/// an unknown key's message does not make a broken schema one.
#[test]
fn test_a_refusal_is_classed_by_its_violations_kind_not_its_text() {
    let breaks = Violation::Breaks {
        path: "sync.auto_sync".to_string(),
        detail: "a bool".to_string(),
    };
    let unknown = Violation::UnknownKey {
        path: "zzz".to_string(),
        site: "the top level".to_string(),
        known: Vec::new(),
    };
    let lookalike = "unknown key.yaml: `sync.auto_sync` breaks the schema".to_string();
    assert!(matches!(
        super::refused(&[(breaks, lookalike)]),
        crate::error::AppError::ConfigBreaksSchema { .. }
    ));
    assert!(matches!(
        super::refused(&[(unknown, "not words of an unknown key".to_string())]),
        crate::error::AppError::ConfigUnknownKey { .. }
    ));
}
