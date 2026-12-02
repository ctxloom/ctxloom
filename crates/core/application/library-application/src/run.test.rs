//! `run --no-context` at the application port (owner OD-38, 2026-11-13).

use crate::fakes::{plain, Setup, ENVELOPE};
use crate::{AppError, RunRequest};

const DEMO: &[(&str, &str)] = &[
    ENVELOPE,
    ("fragments/rules.md", "RULES-BODY\n"),
    ("mcp/ledger.yaml", "command: ledger\n"),
    ("prompts/review.md", "REVIEW-BODY\n"),
];

const PROJECT: &[(&str, &str)] = &[ENVELOPE, ("profiles/dev.yaml", "bundles: [demo]\n")];

const AGENT: &str = "schema_version: 9\nagents:\n  dev:\n    engine: opencode\n    profiles: [dev]\n    engines:\n      opencode:\n        model: anthropic/haiku\n        permissions:\n          edit: ask\ndefault_agent: dev\n";

fn library(layers: &[&str]) -> crate::Library {
    Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers,
        ..Setup::default()
    }
    .library()
}

fn no_context(request: RunRequest) -> RunRequest {
    RunRequest {
        no_context: true,
        prompt: "hello".to_string(),
        ..request
    }
}

// OD-38: the default agent's profile would carry a fragment, a command and
// an MCP server; with no context the plan carries none of them, and the
// agent's own engine, model and permissions stand.
#[test]
fn test_a_run_with_no_context_carries_no_context_and_no_server_on_the_agent_s_engine() {
    let library = library(&[AGENT]);
    let with = library
        .dry_run(&plain(), &RunRequest::default())
        .result
        .unwrap()
        .plan;
    assert!(with.context.contains("RULES-BODY"), "{}", with.context);
    assert!(!with.surfaces.mcp.is_empty());
    assert!(
        !with.surfaces.no_context,
        "an ordinary run is offered servers"
    );
    let planned = library.dry_run(&plain(), &no_context(RunRequest::default()));
    let plan = planned.result.unwrap().plan;
    assert_eq!(plan.context, "");
    assert!(plan.fragments.is_empty(), "{:?}", plan.fragments);
    assert!(plan.profiles.is_empty(), "{:?}", plan.profiles);
    assert!(plan.surfaces.mcp.is_empty(), "{:?}", plan.surfaces.mcp);
    assert!(plan.surfaces.commands.is_empty());
    assert!(plan.surfaces.skills.is_empty());
    assert!(plan.surfaces.hooks.is_empty());
    assert!(plan.surfaces.deny_tools.is_empty());
    // The engine is told so, and registers no server of ctxloom's either.
    assert!(plan.surfaces.no_context);
    assert_eq!(plan.tokens, 0);
    assert_eq!(plan.prompt, "hello");
    assert_eq!(plan.engine, "opencode");
    assert_eq!(plan.model, "anthropic/haiku");
    assert_eq!(plan.permissions.as_deref(), Some(r#"{"edit":"ask"}"#));
    // The statusline is the engine's own setup: it stays as configured.
    assert_eq!(plan.surfaces.statusline, with.surfaces.statusline);
    // A named agent is the one planned.
    let named = library
        .dry_run(
            &plain(),
            &no_context(RunRequest {
                agent: "dev".to_string(),
                ..RunRequest::default()
            }),
        )
        .result
        .unwrap()
        .plan;
    assert_eq!(
        (named.engine.as_str(), named.context.as_str()),
        ("opencode", "")
    );
}

// With no agent configured at all, a run with no context is planned on the
// default engine (an ordinary run would be refused for want of an agent).
#[test]
fn test_a_run_with_no_context_needs_no_agent() {
    let library = library(&["schema_version: 9\n"]);
    assert!(matches!(
        library.dry_run(&plain(), &RunRequest::default()).result,
        Err(AppError::LaunchNoAgents)
    ));
    let plan = library
        .dry_run(&plain(), &no_context(RunRequest::default()))
        .result
        .unwrap()
        .plan;
    assert_eq!(plan.engine, "claude-code");
    assert_eq!(plan.context, "");
    assert!(plan.surfaces.mcp.is_empty());
}

// `run --engine X` runs that engine with its defaults, with no agent named
// (run.feature's `--engine` Rule): a project with no agent at all is planned,
// never refused for want of one, so the engine is judged next (ruling 73's
// order). An engine this build does not drive reaches the plan as
// `engine_named` alone (ruling 73d), and is planned on the default engine.
#[test]
fn test_a_run_naming_an_engine_needs_no_agent() {
    let library = library(&["schema_version: 9\n"]);
    for (request, engine) in [
        (
            RunRequest {
                engine: "opencode".to_string(),
                ..RunRequest::default()
            },
            "opencode",
        ),
        (
            RunRequest {
                engine_named: true,
                ..RunRequest::default()
            },
            "claude-code",
        ),
    ] {
        let plan = library
            .dry_run(
                &plain(),
                &RunRequest {
                    prompt: "hello".to_string(),
                    ..request
                },
            )
            .result
            .unwrap_or_else(|e| panic!("{engine}: {e:?}"))
            .plan;
        assert_eq!((plan.agent.as_str(), plan.engine.as_str()), ("", engine));
    }
}

// OD-38: no context beside a selection of context is refused, naming both.
#[test]
fn test_no_context_beside_a_selection_of_context_is_refused() {
    let library = library(&[AGENT]);
    let s = |text: &str| vec![text.to_string()];
    for (request, flag) in [
        (
            RunRequest {
                profile: "dev".to_string(),
                ..RunRequest::default()
            },
            "--profile",
        ),
        (
            RunRequest {
                fragments: s("demo#fragments/rules"),
                ..RunRequest::default()
            },
            "--fragment",
        ),
        (
            RunRequest {
                tags: s("x"),
                ..RunRequest::default()
            },
            "--tag",
        ),
    ] {
        match library.dry_run(&plain(), &no_context(request)).result {
            Err(AppError::NoContextExclusive { other }) => assert_eq!(other, flag),
            other => panic!("{flag}: {:?}", other.err()),
        }
    }
}

// ---- the project's `.env` as the plan's templates read it (threefold-canyon) ----

const DOTENV_CONFIG: &str = "schema_version: 10\nengines:\n  claude-code:\n    env:\n      A_KEY: \"${dotenv:OC_KEY}\"\n      B_KEY: \"${env:SET_BY_HER}\"\n      C_KEY: \"${env:FROM_EITHER}\"\n";

fn dotenv_plan(
    trusted: bool,
    environ: &'static [(&'static str, &'static str)],
) -> run_ports::ProjectDotenv {
    dotenv_plan_of(trusted, environ, true)
}

fn dotenv_plan_of(
    trusted: bool,
    environ: &'static [(&'static str, &'static str)],
    has_file: bool,
) -> run_ports::ProjectDotenv {
    let library = Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers: &[DOTENV_CONFIG, "schema_version: 10\n"],
        environ,
        dotenv: has_file.then_some("OC_KEY=file-key\nFROM_EITHER=either\nSET_BY_HER=file-too\nUNNAMED=never\nbroken line\n"),
        ..Setup::default()
    }
    .library();
    let flags = crate::Flags { trusted, ..plain() };
    let previewed = library
        .dry_run(
            &flags,
            &RunRequest {
                engine: "claude-code".to_string(),
                profile: "dev".to_string(),
                ..RunRequest::default()
            },
        )
        .result;
    previewed.map(|p| p.plan.dotenv).unwrap_or_default()
}

// only the names a template reads leave the plan, and `env:` references her
// own environment satisfies read nothing of the file
#[test]
fn test_a_trusted_plan_carries_only_the_dotenv_entries_its_templates_name() {
    let got = dotenv_plan(true, &[("SET_BY_HER", "hers")]);
    let entries = got.entries().expect("the file was read");
    assert_eq!(
        entries.keys().map(String::as_str).collect::<Vec<_>>(),
        ["FROM_EITHER", "OC_KEY"]
    );
    assert_eq!(entries["OC_KEY"], "file-key");
    assert!(!format!("{got:?}").contains("file-key"), "{got:?}");
}

#[test]
fn test_an_untrusted_plan_holds_the_dotenv_back_and_reads_nothing() {
    assert_eq!(dotenv_plan(false, &[]), run_ports::ProjectDotenv::HeldBack);
}

// an untrusted project with no `.env` has nothing held back: its references
// are unset, and the run says which
#[test]
fn test_an_untrusted_plan_with_no_dotenv_holds_nothing_back() {
    assert_eq!(
        dotenv_plan_of(false, &[], false),
        run_ports::ProjectDotenv::Absent
    );
    assert_eq!(
        dotenv_plan_of(true, &[], false),
        run_ports::ProjectDotenv::Absent
    );
}

// The `.env` is no seal key source: a trusted project's file that names one is
// said, by name, whether or not any template reads the file (template-free
// fixture A) and whether or not one does (fixture B, DOTENV_CONFIG).
const SEAL_ENV: &str =
    "CTXLOOM_SEAL_KEY=0101\nexport CTXLOOM_SEAL_KEY_PREVIOUS=0202\nOC_KEY=file-key\n";

fn seal_notices(trusted: bool, config: &'static str) -> Vec<String> {
    let library = Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers: &[config, "schema_version: 10\n"],
        dotenv: Some(SEAL_ENV),
        ..Setup::default()
    }
    .library();
    let flags = crate::Flags { trusted, ..plain() };
    let out = library.dry_run(
        &flags,
        &RunRequest {
            engine: "claude-code".to_string(),
            profile: "dev".to_string(),
            ..RunRequest::default()
        },
    );
    out.notices
        .iter()
        .filter(|n| matches!(n, crate::Notice::DotenvSealKey(_)))
        .map(|n| format!("{n:?}"))
        .collect()
}

#[test]
fn test_a_trusted_dotenv_naming_the_seal_key_is_said_with_no_template() {
    let said = seal_notices(true, "schema_version: 10\n");
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].contains("CTXLOOM_SEAL_KEY\"") && said[1].contains("CTXLOOM_SEAL_KEY_PREVIOUS")
    );
    assert!(
        said.iter()
            .all(|s| !s.contains("0101") && !s.contains("0202")),
        "never a value: {said:?}"
    );
}

#[test]
fn test_a_trusted_dotenv_naming_the_seal_key_is_said_with_a_template() {
    assert_eq!(seal_notices(true, DOTENV_CONFIG).len(), 2);
}

#[test]
fn test_an_untrusted_dotenv_is_not_opened_and_says_nothing_of_a_seal_key() {
    assert!(seal_notices(false, "schema_version: 10\n").is_empty());
    assert!(seal_notices(false, DOTENV_CONFIG).is_empty());
}

// A run that names an engine and no agent says the engine's own settings and
// where each environment variable comes from; one that names neither has none.
#[test]
fn test_a_run_naming_an_engine_and_no_agent_reports_the_engines_settings() {
    let layers = ["schema_version: 10\nengines:\n  opencode:\n    env:\n      OPENCODE_API_KEY: \"${env:MY_OC_KEY}\"\n      TEAM_MODE: literal\n", "schema_version: 10\n"];
    let library = Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers: &layers,
        ..Setup::default()
    }
    .library();
    let plan = |engine: &str| {
        library
            .dry_run(
                &plain(),
                &RunRequest {
                    engine: engine.to_string(),
                    profile: "dev".to_string(),
                    ..RunRequest::default()
                },
            )
            .result
            .unwrap_or_else(|e| panic!("{e:?}"))
            .plan
    };
    let named = plan("opencode");
    let settings = named.settings.expect("the engine's settings");
    assert_eq!(settings.env.value, ["OPENCODE_API_KEY", "TEAM_MODE"]);
    let from: Vec<(&str, &str)> = settings
        .env
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.from.as_str()))
        .collect();
    assert_eq!(
        from,
        [
            ("OPENCODE_API_KEY", "env:MY_OC_KEY"),
            ("TEAM_MODE", "literal")
        ]
    );
    assert!(plan("").settings.is_none());
}
