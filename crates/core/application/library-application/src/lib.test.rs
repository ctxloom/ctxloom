//! The application's behaviour over in-memory ports. Each test names the Go
//! behaviour (a Gherkin scenario, a Go test, or a golden of
//! `crates/root/bin/ctxloom/fixtures/golden`) it holds the application to.

use crate::fakes::{plain, Setup, CONFIG, ENVELOPE};
use crate::{AppError, AssembleRequest, ItemKind, Notice, RunRequest, SearchRequest};
use coded_diagnostic::Diagnostic;
use exit_code::{Exit, ExitClass};

const DEMO: &[(&str, &str)] = &[
    ENVELOPE,
    (
        "fragments/golang.md",
        "---\ndescription: when editing Go code\ntags: [go]\n---\nGO-RULES\n",
    ),
    ("fragments/testing.md", "# testing\n\nTEST-BODY\n"),
    (
        "fragments/dist.md",
        "---\ntags: [distilled]\n---\nlong form\n",
    ),
    (
        "fragments/dist.distilled.md",
        // The source's digest (T30): the form is fresh.
        "---\nsource_sha256: 1e6de09466e07ecb91f3f923292ba979acc739dc0d20700659e433e1859f8be5\n---\nshort form\n",
    ),
    (
        "prompts/review.md",
        "---\ndescription: Review code\n---\nREVIEW-BODY\n",
    ),
    (
        "mcp/tree-sitter.yaml",
        "command: tree-sitter\nargs: [--stdio]\n",
    ),
    ("mcp/remote.yaml", "url: https://mcp.example.com/v1\n"),
];

const PROJECT: &[(&str, &str)] = &[
    ENVELOPE,
    (
        "profiles/dev.yaml",
        "description: dev profile\nparents: [base]\nbundles: [demo]\ntags: [team]\n",
    ),
    (
        "profiles/base.yaml",
        "description: base\nbundles: [demo]\nexclude_mcp: [remote]\n",
    ),
    ("profiles/broken.yaml", "bundles: [does-not-exist]\n"),
];

fn setup<'a>(layers: &'a [&'a str]) -> Setup<'a> {
    Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers,
        ..Setup::default()
    }
}

fn ok<T>(outcome: crate::Outcome<T>) -> T {
    match outcome.result {
        Ok(value) => value,
        Err(e) => panic!("{e:?}"),
    }
}

// bundle.feature: the listing summarizes each bundle by version and content.
#[test]
fn test_the_bundle_listing_counts_what_each_bundle_holds() {
    let list = ok(setup(&[CONFIG]).library().bundle_list(&plain()));
    let demo = list.rows.iter().find(|r| r.name == "demo").unwrap();
    assert_eq!(
        (
            demo.fragment_count,
            demo.command_count,
            demo.mcp_count,
            demo.profile_count
        ),
        (3, 1, 2, 0)
    );
    assert_eq!(demo.reference, "ctxloom+local:demo");
    assert_eq!(demo.version, "1.0.0");
    let project = list.rows.iter().find(|r| r.name == "project").unwrap();
    assert_eq!(project.profile_count, 3);
}

// fault_tolerance.feature: a malformed bundle is skipped and named, and the
// listing goes on (golden bad-bundle-list-json).
#[test]
fn test_a_malformed_bundle_is_skipped_with_a_notice_and_the_listing_goes_on() {
    let bad: &[(&str, &str)] = &[("bundle.yaml", "schema_version: 5\nversion: 1.0.0\n")];
    let out = Setup {
        bundles: &[("good", DEMO), ("newer", bad)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library()
    .bundle_list(&plain());
    assert_eq!(out.notices.len(), 1);
    assert!(matches!(out.notices[0], Notice::BundleSkipped { .. }));
    let rows = out.result.unwrap().rows;
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["good"]
    );
}

// doctor.feature: "A bundle in the old metadata layout is a warning naming
// the git mv" (step 10c U5, D15): the bundles whose metadata is in the old
// layout, each its refusal, and no bundle unreadable for another reason.
#[test]
fn test_old_layouts_are_the_bundles_in_the_old_layout_alone() {
    let old: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "skills/.review.meta.yaml",
            "description: in the old place\n",
        ),
    ];
    let bad: &[(&str, &str)] = &[("bundle.yaml", "")];
    let library = Setup {
        bundles: &[("good", DEMO), ("demo", old), ("empty", bad)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library();
    let found = library.old_layouts(&plain()).result.unwrap();
    assert!(
        matches!(
            &found[..],
            [library::BundleError::OldLayout { bundle, .. }] if bundle == "demo"
        ),
        "{found:?}"
    );
}

// bundle show of a bundle that is there and cannot be read says so; of one
// that is not there, "bundle not found" (golden bad-show-*).
#[test]
fn test_showing_an_unreadable_bundle_names_the_fault_and_a_missing_one_is_not_found() {
    let bad: &[(&str, &str)] = &[("bundle.yaml", "")];
    let library = Setup {
        bundles: &[("empty", bad)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library();
    let unreadable = library.bundle_show(&plain(), "empty").result.unwrap_err();
    assert!(matches!(unreadable, AppError::BundleUnreadable { .. }));
    let missing = library.bundle_show(&plain(), "nosuch").result.unwrap_err();
    assert!(matches!(missing, AppError::Declined(_)));
    // Ruling 152: a bundle nobody has declines the request.
    assert_eq!(missing.exit(), Exit::REFUSED);
}

// atomic_writes.feature (owner T27, D15, QUESTIONS 2(a)): a bundle whose
// metadata is in the old layout is refused by its own code, the paths named
// from the project's root as the `git mv` is typed; a listing lists the rest
// and names it with the skipped-bundle notice.
#[test]
fn test_a_bundle_in_the_old_layout_is_refused_naming_the_move_from_the_projects_root() {
    let old: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "skills/.review.meta.yaml",
            "description: in the old place\n",
        ),
    ];
    let library = Setup {
        bundles: &[("good", DEMO), ("demo", old)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library();
    let refused = library.bundle_show(&plain(), "demo").result.unwrap_err();
    assert_eq!(refused.code(), "library-sidecar-old-layout");
    assert_eq!(refused.exit(), Exit::REFUSED);
    let args: Vec<(String, String)> = refused
        .args()
        .into_iter()
        .filter_map(|(k, v)| match v {
            coded_diagnostic::Arg::Str(s) => Some((k.to_string(), s)),
            _ => None,
        })
        .collect();
    assert!(
        args.contains(&(
            "old".to_string(),
            ".ctxloom/content/bundles/v2/demo/skills/.review.meta.yaml".to_string()
        )) && args.contains(&(
            "new".to_string(),
            ".ctxloom/content/bundles/v2/demo/skills/review/.meta.yaml".to_string()
        )),
        "{args:?}"
    );
    let list = library.bundle_list(&plain());
    assert!(
        matches!(
            &list.notices[..],
            [Notice::BundleSkipped {
                cause: library::BundleError::OldLayout { .. },
                ..
            }]
        ),
        "{:?}",
        list.notices
    );
    let rows = list.result.unwrap().rows;
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["good"]
    );
}

// config.feature / fault_tolerance.feature: an unknown key is refused naming
// it; --degraded warns and carries on without it.
#[test]
fn test_an_unknown_config_key_is_refused_and_degraded_drops_it_with_a_warning() {
    let layers = ["schema_version: 9\nzzz: 1\n"];
    let library = setup(&layers).library();
    let refused = library.bundle_list(&plain());
    // Hand-test 2026-11-10: the refusal names each violation; a warning of
    // the same violation beside it said it twice.
    assert!(
        !refused
            .notices
            .iter()
            .any(|n| matches!(n, Notice::Finding { text, .. } if text.contains("unknown key"))),
        "the refusal is said once: {:?}",
        refused.notices
    );
    match refused.result {
        Err(AppError::ConfigUnknownKey { violations }) => {
            assert!(violations.contains("unknown key `zzz`"), "{violations}");
        }
        other => panic!("{:?}", other.err()),
    }
    let degraded = crate::Flags {
        degraded: true,
        ..plain()
    };
    let out = library.bundle_list(&degraded);
    assert!(out.result.is_ok());
    assert!(out
        .notices
        .iter()
        .any(|n| matches!(n, Notice::Finding { text, .. } if text.contains("unknown key `zzz`"))));
}

// config_version_refusal_test.go: owner override of Go, D15, 2026-11-03: a
// layer of another generation (newer, older, unstamped, not a number) is
// refused, naming it, with exit 48.
#[test]
fn test_a_config_of_another_generation_is_refused() {
    for layer in [
        "schema_version: 11\neditor:\n  command: vim\n",
        "schema_version: 6\neditor:\n  command: vim\n",
        "editor:\n  command: vim\n",
        "schema_version: abc\n",
    ] {
        let layers = [layer];
        let refused = setup(&layers)
            .library()
            .config_show(&plain(), Some("editor"), false)
            .result
            .err()
            .unwrap_or_else(|| panic!("{layer:?} was read"));
        assert!(
            matches!(
                refused,
                AppError::ConfigNewer { .. }
                    | AppError::ConfigOlder { .. }
                    | AppError::ConfigVersionUnreadable { .. }
            ),
            "{layer:?}: {refused:?}"
        );
        assert_eq!(refused.exit(), Exit::REFUSED);
    }
}

// generation 9 (OD-10): Go's bare-name `companions:` list is read as the
// names it registers, each enabled.
#[test]
fn test_a_config_registering_companions_by_bare_name_is_migrated_to_names() {
    for generation in [7, 8] {
        let layer = format!("schema_version: {generation}\ncompanions: [acme, ltk]\n");
        let layers = [layer.as_str()];
        let rows = ok(setup(&layers).library().companion_list(&plain()));
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["acme", "ltk"]);
    }
}

#[test]
fn test_a_config_without_bare_companions_loads_from_generation_7_on() {
    for layer in [
        "schema_version: 7\neditor:\n  command: vim\n",
        "schema_version: 8\neditor:\n  command: vim\ncompanions: []\n",
        "schema_version: 9\neditor:\n  command: vim\n",
    ] {
        let layers = [layer];
        let shown = ok(setup(&layers)
            .library()
            .config_show(&plain(), Some("editor"), false));
        assert_eq!(shown.json["command"], "vim", "{layer:?}");
    }
}

// merge.go dropEnginelessAgents: an agent naming neither an engine nor a profile
// is dropped with a warning.
#[test]
fn test_an_agent_bound_to_nothing_is_dropped_with_a_warning() {
    let layers = ["schema_version: 9\nagents:\n  ghost: {}\n  real:\n    engine: claude-code\n"];
    let out = setup(&layers).library().agent_list(&plain());
    assert_eq!(out.notices.len(), 1);
    let rows = out.result.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["real"]
    );
}

// Owner ruling 2026-12-01: the agent a function of ctxloom's own runs is the one
// the infrastructure map names for it, whatever it is called; no key, no agent.
#[test]
fn test_the_infrastructure_agent_is_the_one_named_for_the_function() {
    use crate::Function;
    let layers = ["schema_version: 10\nagents:\n  distiller:\n    engine: claude-code\n  small:\n    engine: opencode\n    env: {A: '${env:A}'}\ninfrastructure:\n  titling: small\n"];
    let library = setup(&layers).library();
    // A project's `env` is held back until it is trusted.
    let trusted = crate::Flags {
        trusted: true,
        ..plain()
    };
    let titling = library
        .infrastructure_agent(&trusted, Function::Titling)
        .result
        .unwrap()
        .expect("named");
    assert_eq!(
        (titling.name.as_str(), titling.engine.as_str()),
        ("small", "opencode")
    );
    assert_eq!(titling.env, ["A"]);
    let distilling = library
        .infrastructure_agent(&trusted, Function::Distilling)
        .result
        .unwrap();
    assert!(
        distilling.is_none(),
        "an agent called distiller is no one's by its name"
    );
}

// confload overlay: the environment overrides the files, --config-set the
// environment; a malformed --config-set is a notice.
#[test]
fn test_overrides_beat_the_files_and_a_malformed_flag_is_a_notice() {
    let layers = ["schema_version: 9\neditor:\n  command: vim\n"];
    let library = Setup {
        environ: &[("CTXLOOM_CONFIG_EDITOR_COMMAND", "nano")],
        ..setup(&layers)
    }
    .library();
    let from_env = ok(library.config_show(&plain(), Some("editor"), false));
    assert_eq!(from_env.json["command"], "nano");
    let flags = crate::Flags {
        config_set: vec!["editor.command=code".to_string(), "noequals".to_string()],
        ..plain()
    };
    let out = library.config_show(&flags, Some("editor"), false);
    assert_eq!(out.notices.len(), 1);
    assert_eq!(out.result.unwrap().json["command"], "code");
}

// config.feature: an unknown section is refused and the real ones named; a
// section that is not set shows its zero.
#[test]
fn test_config_sections_show_their_zero_and_an_unknown_one_is_refused() {
    let library = setup(&[CONFIG]).library();
    let unknown = library
        .config_show(&plain(), Some("nonsense"), false)
        .result;
    assert!(matches!(unknown, Err(AppError::UnknownSection { .. })));
    let delegation = ok(library.config_show(&plain(), Some("delegation"), false));
    assert_eq!(delegation.json, serde_json::json!({}));
    let companions = ok(library.config_show(&plain(), Some("companions"), false));
    assert_eq!(companions.json, serde_json::json!([]));
    let workspace = ok(library.config_show(&plain(), Some("workspace"), false));
    assert_eq!(workspace.json, serde_json::json!(""));
}

// command.feature: a command listing with a misspelled --bundle is refused.
#[test]
fn test_a_listing_of_a_bundle_nobody_has_is_refused_naming_the_bundles() {
    let library = setup(&[CONFIG]).library();
    match library
        .item_list(&plain(), ItemKind::Command, "nosuch")
        .result
    {
        Err(AppError::NoBundleNamed { known, .. }) => assert_eq!(known, "demo, project"),
        other => panic!("{:?}", other.err()),
    }
    let list = ok(library.item_list(&plain(), ItemKind::Fragment, "demo"));
    assert_eq!(list.rows.len(), 3);
    assert_eq!(list.rows[0].reference, "demo#fragments/dist");
}

// fault_tolerance.feature: an unknown fragment names what there is; a garbage
// reference says what it should have been; a command reference given to
// fragment show is a kind mismatch.
#[test]
fn test_showing_an_item_names_what_is_wrong_with_the_reference() {
    let library = setup(&[CONFIG]).library();
    match library
        .item_show(&plain(), ItemKind::Fragment, "demo#fragments/nope", false)
        .result
    {
        Err(AppError::ItemMissing { available, .. }) => {
            assert_eq!(available, "dist, golang, testing");
        }
        other => panic!("{:?}", other.err()),
    }
    let garbage = library.item_show(&plain(), ItemKind::Fragment, "garbage", false);
    assert!(matches!(garbage.result, Err(AppError::BadReference { .. })));
    let kind = library.item_show(&plain(), ItemKind::Fragment, "demo#commands/review", false);
    assert!(matches!(kind.result, Err(AppError::WrongKind { .. })));
    let distilled =
        ok(library.item_show(&plain(), ItemKind::Fragment, "demo#fragments/dist", true));
    assert!(distilled.distilled);
    assert_eq!(distilled.content.trim(), "short form");
    let raw = ok(library.item_show(&plain(), ItemKind::Fragment, "demo#fragments/dist", false));
    assert!(!raw.distilled);
}

// premise_test.go / fragment premises: only premised fragments, by qualified name.
#[test]
fn test_the_premises_list_only_premised_fragments() {
    let premises = ok(setup(&[CONFIG]).library().premises(&plain()));
    assert_eq!(premises.fragments.len(), 1);
    assert_eq!(premises.fragments[0].name, "demo#fragments/golang");
}

// skills.go: a package's mode is the file's execute bit; a skill whose
// SKILL.md has no frontmatter is withheld with a warning.
#[test]
fn test_a_skill_mode_is_the_sidecars_declaration_and_a_headless_skill_is_withheld() {
    // Owner ruling 2026-11-12: the sidecar's `executable:` alone says, on
    // every OS; a mode on disk (here SKILL.md's) is never read.
    let reviewer: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "skills/reviewer/SKILL.md",
            "---\nname: reviewer\ndescription: Reviews\n---\n\nbody\n",
        ),
        ("skills/reviewer/scripts/run.sh", "#!/bin/sh\n"),
        (
            "skills/reviewer/.meta.yaml",
            "executable:\n  - scripts/run.sh\n",
        ),
        ("skills/headless/SKILL.md", "no frontmatter\n"),
    ];
    let library = Setup {
        bundles: &[("vault", reviewer)],
        layers: &[CONFIG],
        executable: &["skills/reviewer/SKILL.md"],
        ..Setup::default()
    }
    .library();
    let shown = ok(library.skill_show(&plain(), "vault#skills/reviewer"));
    let modes: Vec<(&str, &str)> = shown
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.mode.as_str()))
        .collect();
    // The metadata is a file of the directory, shown with it (owner T27).
    assert_eq!(
        modes,
        [
            (".meta.yaml", "0644"),
            ("SKILL.md", "0644"),
            ("scripts/run.sh", "0755")
        ]
    );
    assert!(shown.files[0].sha256.starts_with("sha256:"));
    let list = library.skill_list(&plain(), "");
    assert!(list
        .notices
        .iter()
        .any(|n| matches!(n, Notice::Finding { text, .. } if text.contains("headless"))));
    assert_eq!(list.result.unwrap().rows.len(), 1);
    let by_name = ok(library.skill_show(&plain(), "reviewer"));
    assert_eq!(by_name.bundle, "vault");
    let missing = library.skill_show(&plain(), "vault#skills/none").result;
    assert!(matches!(missing, Err(AppError::SkillNotFound { .. })));
}

// profile.feature / profiles.go: the listing names the default agent's
// profiles; a profile that is not there is not found.
#[test]
fn test_the_profile_listing_marks_the_defaults_and_a_missing_profile_is_not_found() {
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\ndefault_agent: dev\n"];
    let library = setup(&layers).library();
    let list = ok(library.profile_list(&plain()));
    let names: Vec<(&str, bool)> = list
        .rows
        .iter()
        .map(|r| (r.name.as_str(), r.default))
        .collect();
    assert_eq!(names, [("base", false), ("broken", false), ("dev", true)]);
    let shown = ok(library.profile_show(&plain(), "dev"));
    assert!(shown.default);
    assert_eq!(shown.bundle, "ctxloom+local:project");
    assert!(library.profile_show(&plain(), "nope").result.is_err());
}

// mcp.feature: the servers listed are the default agent's profiles' bundles',
// minus what a profile excludes.
#[test]
fn test_the_registered_servers_follow_the_default_agents_profiles_and_their_exclusions() {
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\ndefault_agent: dev\n"];
    let library = setup(&layers).library();
    let list = ok(library.mcp_list(&plain()));
    assert_eq!(list.servers.len(), 1);
    assert_eq!(list.servers[0].name, "tree-sitter");
    assert_eq!(list.servers[0].source, "ctxloom+local:demo");
    assert!(library.mcp_show(&plain(), "remote").result.is_err());
    // With no default agent there is no scope, so no server.
    let none = ok(setup(&[CONFIG]).library().mcp_list(&plain()));
    assert!(none.servers.is_empty());
}

// companion.feature: a registered companion is listed with the program its
// name stands for, whether that is on the PATH, and its state; nothing is
// run to say so.
#[test]
fn test_a_companion_is_listed_with_its_program_and_whether_it_is_on_the_path() {
    use ctxloom_ports::CompanionLoadout;
    let layers =
        ["schema_version: 9\ncompanions:\n  acme: {}\n  ltk: {state: disabled}\n  none: {}\n"];
    let (library, mem) = Setup {
        companions: &[("none", CompanionLoadout::Absent)],
        ..setup(&layers)
    }
    .fixture();
    let rows = ok(library.companion_list(&plain()));
    let shown: Vec<(&str, &str, bool, crate::CompanionState)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.program.as_str(), r.exists, r.state))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "acme",
                "ctxloom-companion-acme",
                true,
                crate::CompanionState::Enabled
            ),
            ("ltk", "ltk", true, crate::CompanionState::Disabled),
            (
                "none",
                "ctxloom-companion-none",
                false,
                crate::CompanionState::Enabled
            ),
        ]
    );
    assert!(mem.asked_companions().is_empty(), "nothing is run to list");
}

// search.feature: name matches rank before tag matches; a search needs a
// query or a tag; --type names its vocabulary.
#[test]
fn test_a_search_ranks_names_before_tags_and_refuses_what_it_cannot_answer() {
    let library = setup(&[CONFIG]).library();
    let ask = |query: &str, kind: &str| SearchRequest {
        query: query.to_string(),
        kind: kind.to_string(),
        local: true,
        ..SearchRequest::default()
    };
    let found = ok(library.search(&plain(), &ask("go", "")));
    assert_eq!(found.local[0].name, "golang");
    assert_eq!(found.local[0].r#match, "name");
    let by_tag = ok(library.search(&plain(), &ask("distilled", "fragment")));
    assert_eq!(by_tag.local[0].r#match, "tag");
    assert!(matches!(
        library.search(&plain(), &ask("", "")).result,
        Err(AppError::SearchNothing)
    ));
    assert!(matches!(
        library.search(&plain(), &ask("x", "widget")).result,
        Err(AppError::SearchType { .. })
    ));
    let remote = SearchRequest {
        query: "x".to_string(),
        remote: true,
        ..SearchRequest::default()
    };
    assert_eq!(
        library.search(&plain(), &remote).result.unwrap_err().exit(),
        Exit::REFUSED
    );
}

// run.feature: a dry run names the profiles, fragments and context it would
// carry; an agent and a profile cannot both decide; a tag matching nothing
// fails loudly.
#[test]
fn test_a_dry_run_carries_the_composed_context_and_refuses_what_run_refuses() {
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\n    runtime: host\ndefault_agent: dev\n"];
    let library = setup(&layers).library();
    let plan = ok(library.dry_run(&plain(), &RunRequest::default())).plan;
    assert_eq!(plan.engine, "claude-code");
    assert_eq!(plan.profiles, ["dev"]);
    assert_eq!(plan.runtime, "host");
    // hand-test 2026-11-10: the default agent's settings are said as its own
    // (ruling 72), so the plan names whose they are though no --agent was given.
    assert_eq!(plan.agent, "", "no --agent was given");
    assert_eq!(plan.settings_agent, "dev");
    assert_eq!(
        plan.settings.as_ref().map(|s| s.runtime.source),
        Some("agent")
    );
    assert!(plan.context.contains("TEST-BODY"));
    assert!(
        !plan.context.contains("GO-RULES"),
        "a premised fragment is withheld"
    );
    assert_eq!(
        plan.tokens as usize,
        library::tokens::estimate(&plan.context)
    );
    let both = RunRequest {
        agent: "dev".to_string(),
        profile: "dev".to_string(),
        ..RunRequest::default()
    };
    let refused = library.dry_run(&plain(), &both).result.err().unwrap();
    assert_eq!(refused.exit(), Exit::REFUSED);
    let tag = RunRequest {
        tags: vec!["no-such-tag".to_string()],
        ..RunRequest::default()
    };
    assert!(matches!(
        library.dry_run(&plain(), &tag).result,
        Err(AppError::NoFragments { .. })
    ));
    let fragment = RunRequest {
        fragments: vec!["golang".to_string()],
        ..RunRequest::default()
    };
    let named = ok(library.dry_run(&plain(), &fragment)).plan;
    assert!(
        named.context.contains("GO-RULES"),
        "naming a premised fragment loads it"
    );
}

// fault_tolerance.feature: a profile naming a missing bundle is refused like
// a run (the findings are fatal); --degraded previews past it.
#[test]
fn test_fatal_findings_are_fatal_unless_degraded() {
    let layers = [CONFIG];
    let library = setup(&layers).library();
    let broken = RunRequest {
        profile: "broken".to_string(),
        ..RunRequest::default()
    };
    let strict = ok(library.dry_run(&plain(), &broken));
    assert_eq!(strict.fatal.len(), 1);
    assert_eq!(strict.fatal[0].kind, "bundle");
    assert!(strict.plan.findings[0].fatal);
    let degraded = crate::Flags {
        degraded: true,
        ..plain()
    };
    let past = ok(library.dry_run(&degraded, &broken));
    assert!(past.fatal.is_empty());
    assert_eq!(past.plan.findings.len(), 1);
    assert!(!past.plan.findings[0].fatal);
    let aborted = AppError::aborted(&strict.fatal);
    assert_eq!(aborted.exit(), Exit::FATAL_FINDINGS);
}

// hand-test 2 2026-11-11: a missing bundle was reported three times in one
// dry run (two warnings, then the fatal list). A fatal finding is said by the
// refusal alone; under --degraded, by one warning.
#[test]
fn test_a_missing_bundle_is_reported_once() {
    let layers = [CONFIG];
    let library = setup(&layers).library();
    let broken = RunRequest {
        profile: "broken".to_string(),
        ..RunRequest::default()
    };
    let naming = |notices: &[Notice]| -> Vec<String> {
        notices
            .iter()
            .map(|n| format!("{n:?}"))
            .filter(|n| n.contains("does-not-exist"))
            .collect()
    };
    let strict = library.dry_run(&plain(), &broken);
    assert!(naming(&strict.notices).is_empty(), "{:?}", strict.notices);
    assert_eq!(ok(strict).fatal.len(), 1);
    let degraded = crate::Flags {
        degraded: true,
        ..plain()
    };
    let past = library.dry_run(&degraded, &broken);
    assert_eq!(naming(&past.notices).len(), 1, "{:?}", past.notices);
}

// launch: with no agent the run says which of the three reasons applies.
#[test]
fn test_a_run_with_no_agent_says_why() {
    let library = setup(&[CONFIG]).library();
    let none = library
        .dry_run(&plain(), &RunRequest::default())
        .result
        .err()
        .unwrap();
    assert!(matches!(none, AppError::LaunchNoAgents));
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n"];
    let some = setup(&layers)
        .library()
        .dry_run(&plain(), &RunRequest::default());
    assert!(matches!(some.result, Err(AppError::LaunchNoDefault)));
    let named = RunRequest {
        agent: "nosuch".to_string(),
        ..RunRequest::default()
    };
    // It names the agent asked for and those the project defines.
    let Err(AppError::LaunchNoAgent { name, known }) = library.dry_run(&plain(), &named).result
    else {
        panic!("an undefined agent is refused");
    };
    assert_eq!((name.as_str(), known.as_str()), ("nosuch", "none"));
    let Err(AppError::LaunchNoAgent { known, .. }) =
        setup(&layers).library().dry_run(&plain(), &named).result
    else {
        panic!("an undefined agent is refused");
    };
    assert_eq!(known, "dev");
    let home = Setup {
        home_only: true,
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library();
    assert!(matches!(
        home.dry_run(&plain(), &RunRequest::default()).result,
        Err(AppError::LaunchNoProject)
    ));
}

// operations.AssembleContext: the missing asks and tags are reported, and an
// ask that loads nothing at all is refused.
#[test]
fn test_assembling_reports_what_it_could_not_load() {
    let library = setup(&[CONFIG]).library();
    let request = AssembleRequest {
        fragments: vec!["testing".to_string(), "nope".to_string()],
        ..AssembleRequest::default()
    };
    let assembled = ok(library.assemble(&plain(), &request));
    assert_eq!(assembled.missing_fragments, ["nope"]);
    assert!(assembled.context.contains("TEST-BODY"));
    let nothing = AssembleRequest {
        fragments: vec!["nope".to_string()],
        ..AssembleRequest::default()
    };
    assert!(matches!(
        library.assemble(&plain(), &nothing).result,
        Err(AppError::NoFragments { .. })
    ));
}

// agent.feature: showing a binding reports what it declared and what it
// resolves to; one that does not resolve says so rather than failing.
#[test]
fn test_agent_show_reports_the_declaration_the_resolution_and_a_failure_to_resolve() {
    let layers = ["schema_version: 9\nagents:\n  good:\n    engine: claude-code\n    profiles: [dev]\n  bad:\n    engine: claude-code\n    profiles: [ghost]\n"];
    let library = setup(&layers).library();
    let say = |d: &dyn coded_diagnostic::Diagnostic| d.code().to_string();
    let good = ok(library.agent_show(&plain(), "good", &say));
    let resolved = good.resolved.unwrap();
    assert_eq!(resolved.engine, "claude-code");
    assert_eq!(
        resolved.settings.model.value, None,
        "no model named is no flag"
    );
    assert_eq!(resolved.command, "claude");
    assert_eq!(
        resolved.settings.permissions.value,
        Some(serde_json::json!({"defaultMode": "acceptEdits"}))
    );
    assert_eq!(resolved.settings.session_home.value, "session");
    assert_eq!(resolved.settings.session_home.source, "default");
    assert_eq!(good.requirements.len(), 1);
    assert_eq!(good.requirements[0].command, "tree-sitter");
    assert_eq!(good.requirements[0].sources[0].kind, "mcp");
    let bad = ok(library.agent_show(&plain(), "bad", &say));
    assert!(bad.resolved.is_none());
    assert!(bad
        .resolution_error
        .starts_with("agent \"bad\": compose profiles: profile ghost: "));
    assert!(matches!(
        library.agent_show(&plain(), "nope", &say).result,
        Err(AppError::AgentNotFound { .. })
    ));
}

// bundle show: the whole tree under "==> path <==", or one item.
#[test]
fn test_viewing_a_bundle_dumps_its_tree_or_one_item() {
    let library = setup(&[CONFIG]).library();
    let whole = ok(library.bundle_view(&plain(), "demo", false));
    assert!(whole.content.starts_with("==> bundle.yaml <==\n"));
    assert!(!whole.item);
    let item = ok(library.bundle_view(&plain(), "demo#fragments/dist", true));
    assert!(
        matches!(&item.viewed, crate::Viewed::Body { body, distilled: true, .. } if body == "short form\n"),
        "{:?}",
        item.viewed
    );
    assert!(item.distilled);
    assert!(item.item);
    let mcp = ok(library.bundle_view(&plain(), "demo#mcp/tree-sitter", false));
    assert!(
        matches!(&mcp.viewed, crate::Viewed::Mcp(row) if row.command == "tree-sitter" && row.args == ["--stdio"]),
        "{:?}",
        mcp.viewed
    );
    assert!(matches!(
        library
            .bundle_view(&plain(), "demo#fragments", false)
            .result,
        Err(AppError::ViewPath { .. })
    ));
    assert!(matches!(
        library
            .bundle_view(&plain(), "demo#fragments/nope", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
    assert!(matches!(
        library.bundle_view(&plain(), "demo#hooks/x", false).result,
        Err(AppError::ViewPath { .. } | AppError::NotViewable { .. })
    ));
}

// The in-memory content repository refuses what the real one does: a path
// that leaves the bundle, and writes nothing of the batch.
#[test]
fn test_the_fake_content_repo_refuses_a_path_that_climbs() {
    use ctxloom_ports::{Change, ContentRepo, Put};
    let (_, mem) = Setup::default().fixture();
    let err = mem.apply("demo", &[Change::Write(Put::file("../x", b"evil"))]);
    assert!(err.is_err());
    assert!(mem.paths("demo").is_empty());
    assert!(mem
        .apply("demo", &[Change::Write(Put::file("ok.md", b"fine"))])
        .is_ok());
}

// step 10a U2 (owner ruling 2026-11-17): `profile show` gives a profile's
// select_tags, fragments, hooks and deny_tools, as one-item `bundle show`
// does
#[test]
fn test_a_profile_show_gives_its_selecting_tags_fragments_hooks_and_denied_tools() {
    let full: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "profiles/full.yaml",
            "select_tags: [go]\nfragments:\n  - plain\n  - name: demo#fragments/pri\n    priority: 3\nhooks:\n  unified:\n    pre_tool:\n      - command: lint\n        type: command\ndeny_tools: [Bash]\n",
        ),
    ];
    let library = Setup {
        bundles: &[("demo", DEMO), ("project", full)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .library();
    let shown = ok(library.profile_show(&plain(), "full"));
    assert_eq!(shown.select_tags, ["go"]);
    let fragments: Vec<(&str, i64)> = shown
        .fragments
        .iter()
        .map(|f| (f.name.as_str(), f.priority))
        .collect();
    assert_eq!(fragments, [("plain", 0), ("demo#fragments/pri", 3)]);
    assert_eq!(shown.hooks.unified["pre_tool"][0].command, "lint");
    assert_eq!(shown.deny_tools, ["Bash"]);
}
