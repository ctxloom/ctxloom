//! The pure checks. Go: `cli/doctor.feature` and `doctor_cmd_checks_test.go`
//! (release/0.7).

use library::config::declared::{Declared, DeclaredEngine};

/// What the shipped engines' adapters declare.
fn declared() -> Declared {
    Declared {
        engines: vec![
            DeclaredEngine::new("claude-code", &["subscription", "api-key", "login", "none"]),
            DeclaredEngine::new("opencode", &["provider-keys", "login", "none"]),
        ],
    }
}

use std::sync::Arc;

use auth_application::Auth;
use ctxloom_ports::ExportedVars;

use crate::checks::{self, Status};
use crate::hooks::Stale;

fn files(path: &str, text: &str) -> Vec<(String, String)> {
    vec![(path.to_string(), text.to_string())]
}

/// A blanket .ctxloom ignore rule in any of its spellings warns that it hides the library, with the init remedy; it is a warning rather than a refusal because the library is git-free.
#[test]
fn a_blanket_ignore_rule_warns_and_names_the_install() {
    for rule in [
        ".ctxloom/",
        ".ctxloom",
        "/.ctxloom/",
        ".ctxloom/*",
        ".ctxloom/**",
    ] {
        let check = checks::gitignore(Some(&format!("target/\n{rule}\n")), &[]);
        assert_eq!(check.status, Status::Warn, "{rule}");
        assert!(check.detail.contains("blanket"));
        assert_eq!(check.remedy, "ctxloom init");
    }
}

/// The granular cache and state ignore patterns, or no .gitignore at all, keep the check OK.
#[test]
fn the_granular_patterns_and_no_gitignore_are_quiet() {
    let granular = checks::gitignore(Some(".ctxloom/cache/\n.ctxloom/state/\n"), &[]);
    assert_eq!(granular.status, Status::Ok);
    assert_eq!(checks::gitignore(None, &[]).status, Status::Ok);
}

/// Private state that git can see warns naming the exposed paths and the init remedy, and a blanket rule is reported first.
#[test]
fn private_state_git_can_see_warns_naming_it() {
    let check = checks::gitignore(None, &["/cache", "/state"]);
    assert_eq!(check.status, Status::Warn);
    assert!(
        check.detail.contains("(/cache, /state)"),
        "{}",
        check.detail
    );
    assert_eq!(check.remedy, "ctxloom init");
    let blanket = checks::gitignore(Some(".ctxloom/\n"), &["/cache"]);
    assert!(blanket.detail.contains("blanket"), "{}", blanket.detail);
}

/// The delivered-versus-ingested boundary is stated as info, never OK, saying the ingesting process is not ctxloom's.
#[test]
fn the_ingestion_limit_is_info_and_says_whose_process_it_is() {
    let check = checks::ingestion();
    assert_eq!(check.status, Status::Info);
    assert!(check.detail.contains("a process ctxloom does not own"));
}

/// A config that does not parse, or a missing project or config, makes the setup marker warn rather than fail, so the rest of the diagnosis runs; a valid one is OK.
#[test]
fn a_broken_config_is_a_warning_not_a_failure() {
    let check = checks::setup_marker(true, Some("schema_version: [unclosed\n  - : :\n"), None);
    assert_eq!(check.status, Status::Warn);
    assert_eq!(
        checks::setup_marker(true, Some("schema_version: 8\n"), None).status,
        Status::Ok
    );
    assert_eq!(checks::setup_marker(false, None, None).status, Status::Warn);
    assert_eq!(checks::setup_marker(true, None, None).status, Status::Warn);
}

/// A config that every run refuses is a fail row, with or without a project, carrying the refusal's words and its fix.
#[test]
fn a_config_every_run_refuses_is_a_fail_row_with_its_fix() {
    for has_project in [true, false] {
        let check = checks::setup_marker(
            has_project,
            Some("schema_version: 9\n"),
            Some(("failed to load config: no", "edit it")),
        );
        assert_eq!(check.status, Status::Fail);
        assert_eq!(check.detail, "failed to load config: no");
        assert_eq!(check.remedy, "edit it");
    }
}

/// The setup check is named for both setup and config, while its marker stays project-config.
#[test]
fn the_setup_check_is_named_for_the_config_it_reads() {
    let refused = checks::setup_marker(true, None, Some(("failed to load config: no", "")));
    assert_eq!(refused.name, "setup and config");
    assert_eq!(
        checks::setup_marker(false, None, None).name,
        "setup and config"
    );
}

/// The dependency probe warns when git is missing or has no identity, naming bundle push as what the identity is for, and is OK only with both.
#[test]
fn deps_want_git_and_an_identity() {
    assert_eq!(checks::deps(false, false).status, Status::Warn);
    assert_eq!(checks::deps(false, true).status, Status::Warn);
    assert!(checks::deps(false, true).detail.contains("not on the PATH"));
    assert_eq!(checks::deps(true, false).status, Status::Warn);
    assert!(checks::deps(true, false).detail.contains("has no identity"));
    // What the identity is for: the library no longer commits, but a
    // `bundle push` still does, and the warning names that, not "a commit".
    let warned = checks::deps(true, false);
    assert!(warned.detail.contains("bundle push"), "{}", warned.detail);
    assert!(
        !warned.detail.contains("a commit would fail"),
        "{}",
        warned.detail
    );
    assert_eq!(checks::deps(true, true).status, Status::Ok);
}

/// An agent with neither an engine nor profiles resolves to nothing and warns; an agent with an engine, or no agents at all, is OK.
#[test]
fn an_agent_with_neither_an_engine_nor_profiles_resolves_to_nothing() {
    let bad = "schema_version: 8\nagents:\n  coder:\n    runtime: host\n";
    assert_eq!(checks::agents(Some(bad), &[]).status, Status::Warn);
    let good = "schema_version: 8\nagents:\n  coder:\n    engine: claude-code\n";
    assert_eq!(checks::agents(Some(good), &[]).status, Status::Ok);
    assert_eq!(
        checks::agents(Some("schema_version: 8\n"), &[]).status,
        Status::Ok
    );
}

/// An agent whose engine is a use block is bound; an engine block without use binds nothing and warns.
#[test]
fn an_agent_whose_engine_is_a_use_block_is_bound() {
    let used = "schema_version: 11\nagents:\n  titler:\n    engine:\n      use: opencode\n      opencode:\n        model: m\n";
    assert_eq!(checks::agents(Some(used), &[]).status, Status::Ok);
    let unused =
        "schema_version: 11\nagents:\n  titler:\n    engine:\n      opencode:\n        model: m\n";
    assert_eq!(checks::agents(Some(unused), &[]).status, Status::Warn);
}

/// The stale-hooks row names the event, the dead subcommand and the file to edit by hand, never suggests --fix, and counts entries once there are several.
#[test]
fn the_stale_hooks_row_names_the_event_the_subcommand_and_the_file_to_edit() {
    let stale = vec![(
        ".claude/settings.json".to_string(),
        Stale {
            event: "SessionStart".to_string(),
            sub: "inject-context".to_string(),
        },
    )];
    let check = checks::stale_hooks(&stale);
    assert_eq!(check.status, Status::Warn);
    assert!(check
        .detail
        .contains("SessionStart runs `ctxloom hook inject-context`"));
    assert_eq!(
        check.remedy,
        "delete the entry from .claude/settings.json by hand"
    );
    assert!(!check.remedy.contains("--fix"), "{}", check.remedy);
    assert_eq!(checks::stale_hooks(&[]).status, Status::Ok);
    assert!(!check.detail.contains("entries in all"), "{}", check.detail);
    for count in [2, 3] {
        let many: Vec<_> = (0..count).map(|_| stale[0].clone()).collect();
        assert!(checks::stale_hooks(&many)
            .detail
            .ends_with(&format!("; {count} entries in all")),);
    }
}

/// The stale-hooks remedy names every file holding a stale entry, each once.
#[test]
fn the_stale_hooks_remedy_names_every_file_that_holds_a_stale_entry() {
    let entry = |file: &str| {
        (
            file.to_string(),
            Stale {
                event: "SessionStart".to_string(),
                sub: "inject-context".to_string(),
            },
        )
    };
    let stale = vec![
        entry(".claude/settings.json"),
        entry(".claude/settings.local.json"),
        entry(".claude/settings.json"),
    ];
    let remedy = checks::stale_hooks(&stale).remedy;
    assert!(remedy.contains(".claude/settings.json"), "{remedy}");
    assert!(remedy.contains(".claude/settings.local.json"), "{remedy}");
    assert_eq!(
        remedy.matches(".claude/settings.json").count(),
        1,
        "a file is named once: {remedy}"
    );
}

/// The version row reports the version it is given.
#[test]
fn the_version_row_says_the_version() {
    assert!(checks::version("1.2.3").detail.contains("1.2.3"));
}

/// Registered ctxloom hooks are OK, and having none is informational.
#[test]
fn registered_hooks_are_ok_and_none_is_info() {
    let on = files(
        ".claude/settings.json",
        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"ctxloom hook claude-code execute SessionStart"}]}]}}"#,
    );
    assert_eq!(checks::hooks(&on, "ctxloom").status, Status::Ok);
    assert_eq!(checks::hooks(&[], "ctxloom").status, Status::Info);
}

/// The variables a launch exports.
struct Exports(&'static [&'static str]);

impl ExportedVars for Exports {
    fn is_exported(&self, name: &str) -> bool {
        self.0.contains(&name)
    }
}

const TOKEN: &[&str] = &["CLAUDE_CODE_OAUTH_TOKEN"];

fn credentials(layers: &[&str], exported: &'static [&'static str]) -> checks::Check {
    let layers: Vec<String> = layers.iter().map(ToString::to_string).collect();
    checks::credentials(&layers, &Auth::new(Arc::new(Exports(exported)), declared()))
}

/// A missing claude token warns, not fails, because the primary session shares claude's own login; the row says in the refusal's words what a child agent needs.
#[test]
fn a_missing_claude_token_is_a_warn_row_when_the_primary_can_sign_in() {
    let check = credentials(&["schema_version: 8\n"], &[]);
    assert_eq!(check.check, "credentials");
    assert_eq!(check.status, Status::Warn);
    assert_eq!(
        check.detail,
        "claude-code (auth token): a child agent run of claude-code needs a credential in the environment (any one of: CLAUDE_CODE_OAUTH_TOKEN), and none is set; the primary interactive session can still sign in with claude-code's own login"
    );
    assert_eq!(
        check.remedy,
        "for a child agent, export CLAUDE_CODE_OAUTH_TOKEN, or name the variable it reads in engines.claude-code.auth.<type>.env and export that (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN)"
    );
}

/// Spelling out auth: token behaves like the built-in source and warns when nothing is exported.
#[test]
fn an_explicit_token_source_is_a_warn_row_too() {
    let token = "schema_version: 9\nengines:\n  claude-code:\n    auth: token\n";
    assert_eq!(credentials(&[token], &[]).status, Status::Warn);
}

/// A login-file source serves the primary session only, so no child can run on it and the row warns saying so.
#[test]
fn a_login_file_alone_is_a_warn_row() {
    let both = "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: login\n      login: {file: ~/team.json}\n";
    let check = credentials(&[both], &[]);
    assert_eq!(check.status, Status::Warn);
    assert_eq!(
        check.detail,
        "claude-code (auth file): a child agent run of claude-code needs a credential in the environment (any one of: CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY), and engines.claude-code.auth names only a file, which serves the primary interactive session alone"
    );
}

/// A source made only of environment variables, none exported, shares no login with the primary, so the row fails naming the variable to export.
#[test]
fn a_source_of_variables_alone_missing_is_a_fail_row() {
    let team = "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {TEAM_TOKEN: \"${env:TEAM_TOKEN}\"}\n";
    let check = credentials(&[team], &[]);
    assert_eq!(check.status, Status::Fail);
    assert_eq!(
        check.detail,
        "claude-code (auth token): TEAM_TOKEN is not exported"
    );
    assert_eq!(check.remedy, "export TEAM_TOKEN");
}

/// A fail outranks a warn: one engine nothing can run on fails the whole credentials row.
#[test]
fn an_engine_nothing_can_run_on_fails_the_row_beside_a_warned_one() {
    let mixed = "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {TEAM_TOKEN: \"${env:TEAM_TOKEN}\"}\nagents:\n  c:\n    engine: claude-code\n  o:\n    engine: opencode\n";
    let check = credentials(&[mixed], &[]);
    assert_eq!(check.status, Status::Fail);
    assert_eq!(
        check.detail,
        "claude-code (auth token): TEAM_TOKEN is not exported"
    );
}

/// An exported token is OK, and the row says that doctor does not test whether the engine accepts it.
#[test]
fn an_exported_token_is_ok_and_the_row_says_it_does_not_test_acceptance() {
    let check = credentials(&["schema_version: 8\n"], TOKEN);
    assert_eq!(check.status, Status::Ok);
    assert!(
        check.detail.contains("claude-code (auth token)"),
        "{}",
        check.detail
    );
    assert!(check
        .detail
        .contains("does not test whether the engine accepts it"));
    assert_eq!(check.remedy, "");
}

/// With no config at all the shipped default engine's credential is checked.
#[test]
fn with_no_config_at_all_the_shipped_default_engine_is_checked() {
    assert_eq!(credentials(&[], &[]).status, Status::Warn);
    assert_eq!(credentials(&[], TOKEN).status, Status::Ok);
}

/// A login shared in place needs nothing from the environment, so the row is informational.
#[test]
fn login_needs_no_credential_from_the_environment() {
    let check = credentials(
        &["schema_version: 9\nengines:\n  claude-code:\n    auth: login\n"],
        &[],
    );
    assert_eq!(check.status, Status::Info);
    assert!(check
        .detail
        .contains("no configured engine needs a credential from you"));
}

/// When config layers disagree on auth, the highest layer's setting is the one judged.
#[test]
fn the_auth_of_the_highest_layer_wins() {
    let home = "schema_version: 9\nengines:\n  claude-code:\n    auth: login\n";
    let project = "schema_version: 9\nengines:\n  claude-code:\n    auth: token\n";
    assert_eq!(credentials(&[home, project], &[]).status, Status::Warn);
    assert_eq!(credentials(&[project, home], &[]).status, Status::Info);
}

/// An API key alone satisfies the credential only once api-key is selected, and a configured source replaces the built-in one, so a different variable is then required.
#[test]
fn an_api_key_alone_passes_and_a_configured_source_replaces_the_built_in_one() {
    const KEY: &[&str] = &["ANTHROPIC_API_KEY"];
    // claude-code's default credential type is `subscription` (owner ruling
    // 2026-12-06): the key alone is missing until `use: api-key` selects it
    assert_eq!(
        credentials(&["schema_version: 9\n"], KEY).status,
        Status::Warn
    );
    let selected = "schema_version: 11\nengines:\n  claude-code:\n    auth: { use: api-key }\n";
    assert_eq!(credentials(&[selected], KEY).status, Status::Ok);
    let team = "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {TEAM_TOKEN: \"${env:TEAM_TOKEN}\"}\n";
    let check = credentials(&[team], KEY);
    assert_eq!(check.status, Status::Fail);
    assert!(
        check.detail.contains("TEAM_TOKEN is not exported"),
        "{}",
        check.detail
    );
    assert_eq!(check.remedy, "export TEAM_TOKEN");
    assert_eq!(credentials(&[team], &["TEAM_TOKEN"]).status, Status::Ok);
}

/// A file-only source warns: the primary session can run on it, a child agent cannot, and the remedy names what a child needs.
#[test]
fn a_file_only_source_is_a_warn_row_usable_by_the_primary_not_by_children() {
    let file = "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      file: ~/.claude/.credentials.json\n";
    let check = credentials(&[file], TOKEN);
    assert_eq!(check.status, Status::Warn);
    // Ruling 81: in the words a child's run of it is refused with.
    assert_eq!(
        check.detail,
        "claude-code (auth file): a child agent run of claude-code needs a credential in the environment (any one of: CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY), and engines.claude-code.auth names only a file, which serves the primary interactive session alone"
    );
    assert_eq!(
        check.remedy,
        "name one of those variables in engines.claude-code.auth.<type>.env and export it (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN); the file keeps serving the primary session"
    );
}

/// When several variables of a source are all missing the row says none of them is exported.
#[test]
fn several_variables_missing_are_said_as_none_of_them() {
    let team =
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {A_TOKEN: \"${env:A_TOKEN}\", B_TOKEN: \"${env:B_TOKEN}\"}\n";
    let check = credentials(&[team], &[]);
    assert_eq!(
        check.detail,
        "claude-code (auth token): none of A_TOKEN, B_TOKEN is exported"
    );
}

/// Opencode runs keyless on free models, so a missing optional key is OK and explained, never a failure, and a present key is reported as such.
#[test]
fn opencode_is_keyless_without_its_optional_key_and_never_fails() {
    let config = "schema_version: 9\nagents:\n  o:\n    engine: opencode\n";
    let check = credentials(&[config], &[]);
    assert_eq!(check.status, Status::Ok);
    // hand-test 2026-11-10: no key is exported, so the row does not call it
    // present; it says what `doctor --check credentials` says (rulings 69, 79).
    assert_eq!(
        check.detail,
        "opencode (auth token): not needed: none of ANTHROPIC_API_KEY, OPENAI_API_KEY is exported, so opencode runs keyless on its free models; export one for a provider's models"
    );
    assert_eq!(check.remedy, "");
    let both =
        "schema_version: 9\nagents:\n  c:\n    engine: claude-code\n  o:\n    engine: opencode\n";
    let check = credentials(&[both], TOKEN);
    assert_eq!(check.status, Status::Ok);
    assert!(
        check.detail.starts_with("every configured engine's credential is present: claude-code (auth token) (doctor does not test"),
        "{}",
        check.detail
    );
    assert!(
        check.detail.ends_with("; opencode (auth token): not needed: none of ANTHROPIC_API_KEY, OPENAI_API_KEY is exported, so opencode runs keyless on its free models; export one for a provider's models"),
        "{}",
        check.detail
    );
    let keyed = credentials(&[config], &["OPENAI_API_KEY"]);
    assert_eq!(keyed.status, Status::Ok);
    assert!(
        keyed
            .detail
            .starts_with("every configured engine's credential is present: opencode (auth token)"),
        "{}",
        keyed.detail
    );
}

/// The engines checked are those the agents are bound to: a named engine is checked, the mock needs nothing, and an agent naming none uses the default engine.
#[test]
fn an_agent_naming_an_engine_is_checked_and_one_naming_none_is_the_default() {
    let named = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n";
    assert_eq!(credentials(&[named], &[]).status, Status::Warn);
    let mocked = "schema_version: 9\nagents:\n  dev:\n    engine: mock\n";
    assert_eq!(credentials(&[mocked], &[]).status, Status::Info);
    let silent = "schema_version: 9\nagents:\n  dev:\n    profiles: [p]\n";
    assert_eq!(credentials(&[silent], &[]).status, Status::Warn);
}

/// A config that will not parse is the setup marker's to report, so the credentials row falls back to checking the default engine.
#[test]
fn a_config_that_will_not_parse_is_the_setup_markers_to_report_and_checks_the_default() {
    let check = credentials(&["schema_version: [unclosed\n"], &[]);
    assert_eq!(check.status, Status::Warn);
}

/// An agent bound by a non-empty engine or a non-empty profile list is bound, and an empty profile list binds nothing.
#[test]
fn an_agent_bound_by_profiles_alone_or_engine_alone_is_bound_and_an_empty_list_is_not() {
    let profiles = "schema_version: 8\nagents:\n  a:\n    profiles: [dev]\n";
    assert_eq!(checks::agents(Some(profiles), &[]).status, Status::Ok);
    let engine = "schema_version: 8\nagents:\n  a:\n    engine: claude-code\n";
    assert_eq!(checks::agents(Some(engine), &[]).status, Status::Ok);
    let empty = "schema_version: 8\nagents:\n  a:\n    profiles: []\n";
    assert_eq!(checks::agents(Some(empty), &[]).status, Status::Warn);
}

/// An engine that cannot carry an agent's hooks warns naming each agent, engine and lost event with the edit-engine remedy; no losses is OK.
#[test]
fn test_an_engine_that_cannot_carry_an_agent_s_hook_is_a_warning_naming_each() {
    use library_application::{AgentLosses, NotCarried};
    let ok = checks::not_carried(&[]);
    assert_eq!(ok.check, "not-carried");
    assert_eq!(ok.status, Status::Ok);
    let lost = |event: &str| NotCarried {
        engine: "opencode".to_string(),
        surface: "hooks".to_string(),
        event: event.to_string(),
        reason: format!("no {event}"),
    };
    let warned = checks::not_carried(&[
        AgentLosses {
            agent: "dev".to_string(),
            engine: "opencode".to_string(),
            not_carried: vec![lost("session_end"), lost("pre_tool")],
        },
        AgentLosses {
            agent: "ops".to_string(),
            engine: "opencode".to_string(),
            not_carried: vec![lost("turn_end")],
        },
    ]);
    assert_eq!(warned.status, Status::Warn);
    assert_eq!(
        warned.detail,
        "agent dev on opencode cannot carry hooks: session_end (no session_end), hooks: pre_tool (no pre_tool); agent ops on opencode cannot carry hooks: turn_end (no turn_end)"
    );
    assert!(warned
        .remedy
        .contains("ctxloom agent edit <name> --engine <engine>"));
}

/// Companions that answered are named; one that is off the PATH, whose probe failed, or whose loadout does not parse is a warning saying why, with a disable remedy.
#[test]
fn test_the_registered_companions_are_named_and_one_that_gives_nothing_is_a_warning() {
    use library_application::{CompanionInit, Notice, Outcome};
    let answered = |names: &[&str]| -> Vec<CompanionInit> {
        names
            .iter()
            .map(|n| CompanionInit {
                name: (*n).to_string(),
                init: library::loadout::InitLoadout::default(),
            })
            .collect()
    };
    let none = checks::companions(&Outcome {
        result: Ok(Vec::new()),
        notices: Vec::new(),
    });
    assert_eq!(none.check, "companions");
    assert_eq!(
        (none.status, none.detail.as_str()),
        (Status::Ok, "no enabled companion gives a loadout")
    );
    let ok = checks::companions(&Outcome {
        result: Ok(answered(&["acme", "ltk"])),
        notices: Vec::new(),
    });
    assert_eq!(
        (ok.status, ok.detail.as_str()),
        (Status::Ok, "answering: acme, ltk")
    );
    let warned = checks::companions(&Outcome {
        result: Ok(answered(&["acme"])),
        notices: vec![
            Notice::CompanionNotOnPath {
                name: "reprise".to_string(),
                program: "reprise".to_string(),
            },
            Notice::LoadoutProbeFailed {
                name: "x".to_string(),
                detail: "did not answer within 3000ms".to_string(),
            },
            Notice::LoadoutUnparseable {
                name: "garbled".to_string(),
                cause: library::BundleError::LoadoutEmpty { bytes: 3 },
            },
        ],
    });
    assert_eq!(warned.status, Status::Warn);
    assert_eq!(
        warned.detail,
        "reprise: its program reprise is not on PATH; x: its loadout probe failed (did not answer within 3000ms); garbled: its loadout does not parse"
    );
    assert!(warned.remedy.contains("ctxloom companion disable <name>"));
}

/// A worktree ctxloom did not create is named with its branch, merged and dirty states and the exact commands that remove it, forced only where the safe forms would refuse.
#[test]
fn a_foreign_worktree_is_named_with_its_states_and_the_commands_that_remove_it() {
    use ctxloom_ports::{ForeignListing, ForeignWorktree};
    let listing = ForeignListing::Listed(vec![
        ForeignWorktree {
            path: "/w/proj--stale-feature".to_string(),
            branch: "stale-feature".to_string(),
            merged: Some(false),
            dirty: Some(true),
        },
        ForeignWorktree {
            path: "/w/proj--done".to_string(),
            branch: "done".to_string(),
            merged: Some(true),
            dirty: Some(false),
        },
    ]);
    let check = checks::foreign_worktrees(Some("/p"), &listing);
    assert_eq!(check.check, "foreign-worktrees");
    assert_eq!(check.status, Status::Warn);
    let said = format!("{}\n{}", check.detail, check.remedy);
    assert!(
        said.contains("2 worktree(s) ctxloom did not create"),
        "{said}"
    );
    assert!(
        said.contains("/w/proj--stale-feature (branch stale-feature, unmerged, dirty)"),
        "{said}"
    );
    assert!(
        said.contains("/w/proj--done (branch done, merged, clean)"),
        "{said}"
    );
    assert!(
        said.contains("git -C /p worktree remove --force /w/proj--stale-feature"),
        "{said}"
    );
    assert!(said.contains("git -C /p branch -D stale-feature"), "{said}");
    assert!(
        said.contains("git -C /p worktree remove /w/proj--done"),
        "{said}"
    );
    assert!(said.contains("git -C /p branch -d done"), "{said}");
    assert!(!said.contains("--force /w/proj--done"), "{said}");
}

/// A worktree state git did not answer is said as unknown, never assumed, and only the safe removal commands are given.
#[test]
fn a_foreign_worktree_state_not_measured_is_unknown_and_its_commands_safe() {
    use ctxloom_ports::{ForeignListing, ForeignWorktree};
    let listing = ForeignListing::Listed(vec![ForeignWorktree {
        path: "/w/x".to_string(),
        branch: "x".to_string(),
        merged: None,
        dirty: None,
    }]);
    let check = checks::foreign_worktrees(Some("/p"), &listing);
    let said = format!("{}\n{}", check.detail, check.remedy);
    assert!(
        said.contains("/w/x (branch x, merge state unknown, dirty state unknown)"),
        "{said}"
    );
    assert!(said.contains("git -C /p worktree remove /w/x"), "{said}");
    assert!(said.contains("git -C /p branch -d x"), "{said}");
    assert!(!said.contains("--force") && !said.contains("-D"), "{said}");
}

/// A detached foreign worktree has no branch, so no branch-delete command is offered.
#[test]
fn a_detached_foreign_worktree_names_no_branch_command() {
    use ctxloom_ports::{ForeignListing, ForeignWorktree};
    let listing = ForeignListing::Listed(vec![ForeignWorktree {
        path: "/w/x".to_string(),
        branch: String::new(),
        merged: None,
        dirty: Some(false),
    }]);
    let check = checks::foreign_worktrees(Some("/p"), &listing);
    let said = format!("{}\n{}", check.detail, check.remedy);
    assert!(said.contains("/w/x (detached, clean)"), "{said}");
    assert!(!said.contains("branch -"), "{said}");
}

/// No foreign worktrees is OK; no repository or no project is informational; a listing failure warns with its cause.
#[test]
fn no_foreign_worktree_is_ok_and_no_repository_or_project_is_info() {
    use ctxloom_ports::ForeignListing;
    let ok = checks::foreign_worktrees(Some("/p"), &ForeignListing::Listed(Vec::new()));
    assert_eq!(ok.status, Status::Ok);
    assert!(ok.remedy.is_empty());
    let not_git = checks::foreign_worktrees(Some("/p"), &ForeignListing::NotARepository);
    assert_eq!(not_git.status, Status::Info);
    assert!(
        not_git.detail.contains("not a git repository"),
        "{}",
        not_git.detail
    );
    let none = checks::foreign_worktrees(None, &ForeignListing::NotARepository);
    assert_eq!(none.status, Status::Info);
    assert!(none.detail.contains("no project"), "{}", none.detail);
    let failed =
        checks::foreign_worktrees(Some("/p"), &ForeignListing::Unlisted("boom".to_string()));
    assert_eq!(failed.status, Status::Warn);
    assert!(failed.detail.contains("could not list") && failed.detail.contains("boom"));
}

/// A stale distilled form warns, naming each one with the re-distill remedy; none is OK.
#[test]
fn test_a_stale_distilled_form_is_a_warning_naming_each() {
    let ok = checks::stale_distilled(&[]);
    assert_eq!(ok.check, "stale-distilled");
    assert_eq!(ok.status, Status::Ok);
    let warned = checks::stale_distilled(&[
        "demo#fragments/rules".to_string(),
        "demo#commands/review".to_string(),
    ]);
    assert_eq!(warned.status, Status::Warn);
    assert_eq!(
        warned.detail,
        "stale distilled forms (their originals are used instead): demo#fragments/rules, demo#commands/review"
    );
    assert!(warned
        .remedy
        .contains("ctxloom bundle fragment distill <ref>"));
}

/// An agent whose profile names a bundle that is gone fails the agents row, naming the agent and the problem, because its run would be refused.
#[test]
fn test_an_agent_that_does_not_resolve_fails_naming_it_and_why() {
    use library_application::AgentUnresolved;
    let config = "schema_version: 8\nagents:\n  dev:\n    profiles: [work]\n";
    let failed = checks::agents(
        Some(config),
        &[AgentUnresolved {
            agent: "dev".to_string(),
            problems: vec!["bundle not found: mystd".to_string()],
            fix: "run `ctxloom deps pull` or fix the bundle ref, or pass --degraded".to_string(),
        }],
    );
    assert_eq!(failed.check, "agents-resolve");
    assert_eq!(failed.status, Status::Fail);
    assert_eq!(
        failed.detail,
        "agent dev does not resolve, so its run is refused: bundle not found: mystd"
    );
    assert!(
        failed.remedy.contains("ctxloom deps pull"),
        "{}",
        failed.remedy
    );
}

/// Where containers can launch the container row is OK and says the runtime, the image and whether it is built, and the shared filesystem state.
#[test]
fn the_container_row_says_the_tool_the_image_and_the_shared_filesystem_where_containers_launch() {
    let facts = checks::ContainerFacts {
        reachable: true,
        runtime: "podman".to_string(),
        image: "ctxloom-claude:1".to_string(),
        image_present: false,
        shared_fs: "ok".to_string(),
        ..checks::ContainerFacts::default()
    };
    let ok = checks::container(Ok(&facts));
    assert_eq!((ok.check.as_str(), ok.status), ("container", Status::Ok));
    assert_eq!(
        ok.detail,
        "containerized agents can launch here: podman reachable, image ctxloom-claude:1 not built, shared filesystem ok"
    );
}

/// Containers are optional, so where they cannot launch or the check could not be asked, the container row is informational and carries the guidance or reason.
#[test]
fn the_container_row_is_info_with_the_guidance_where_they_do_not_and_where_the_check_failed() {
    let absent = checks::container(Ok(&checks::ContainerFacts {
        guidance: vec!["no container runtime is reachable".to_string()],
        ..checks::ContainerFacts::default()
    }));
    assert_eq!(absent.status, Status::Info, "containers are optional");
    assert!(
        absent.detail.contains("no container runtime is reachable"),
        "{}",
        absent.detail
    );
    let unasked = checks::container(Err("the daemon is not reachable"));
    assert_eq!(unasked.status, Status::Info);
    assert!(
        unasked.detail.contains("the daemon is not reachable"),
        "{}",
        unasked.detail
    );
}

fn wiring(engine: &str, hooks: (bool, bool)) -> checks::EngineWiring {
    checks::EngineWiring {
        engine: engine.to_string(),
        settings_exists: true,
        hooks_present: hooks.0,
        hooks_at_launch: hooks.1,
        statusline: false,
        mcp_present: false,
    }
}

/// The engine-wiring row says per engine whether its settings, hooks (at rest or at launch), statusline and MCP entry are present.
#[test]
fn the_engine_wiring_row_says_each_engines_settings_hooks_and_mcp() {
    let row = checks::engine_wiring(
        &[
            wiring("claude-code", (false, true)),
            wiring("mock", (true, false)),
        ],
        &[],
    );
    assert_eq!(
        (row.check.as_str(), row.status),
        ("engine-wiring", Status::Info)
    );
    assert!(
        row.detail.contains(
            "claude-code: settings present, hooks at launch, statusline absent, mcp absent"
        ),
        "{}",
        row.detail
    );
    assert!(
        row.detail
            .contains("mock: settings present, hooks present, statusline absent, mcp absent"),
        "{}",
        row.detail
    );
}

/// The engine-wiring row warns, with a materialize remedy, when a delivery recorded for an engine is no longer shown in its file.
#[test]
fn the_engine_wiring_row_warns_of_a_delivery_its_file_no_longer_shows() {
    let row = checks::engine_wiring(
        &[wiring("claude-code", (true, false))],
        &[("hooks".to_string(), "claude-code".to_string())],
    );
    assert_eq!(row.status, Status::Warn);
    assert!(row.detail.contains("hooks (claude-code)"), "{}", row.detail);
    assert!(row.remedy.contains("materialize"), "{}", row.remedy);
}

fn found(on: bool, sibling: checks::Sibling) -> checks::BrokerFindings {
    checks::BrokerFindings { on, sibling }
}

fn at(path: &str) -> String {
    path.to_string()
}

/// A sibling that is the pinned version and file is ok, whichever way the
/// switch is.
#[test]
fn test_a_sound_sibling_is_ok_with_the_switch_on_or_off() {
    for on in [true, false] {
        let row = checks::broker(&found(
            on,
            checks::Sibling::Sound {
                path: at("/l/nats-server"),
                version: at("v2.14.10"),
            },
        ));
        assert_eq!((row.check.as_str(), row.status), ("broker", Status::Ok));
        assert!(row.detail.contains("v2.14.10"), "{}", row.detail);
    }
}

/// Where the home runs a broker, a missing, wrong-version, altered or
/// unreadable sibling fails, with the supervisor's own code in the detail
/// and `just install` as the remedy.
#[test]
fn test_a_wrong_sibling_fails_where_the_broker_is_on_naming_its_code() {
    let cases = [
        (
            checks::Sibling::Missing {
                path: at("/l/nats-server"),
            },
            "ctxloom-wiring-broker-missing",
        ),
        (
            checks::Sibling::Version {
                path: at("/l/nats-server"),
                found: at("v2.9.0"),
                expected: at("v2.14.10"),
            },
            "ctxloom-wiring-broker-version",
        ),
        (
            checks::Sibling::Altered {
                path: at("/l/nats-server"),
                found: at("aa"),
                expected: at("bb"),
            },
            "ctxloom-wiring-broker-altered",
        ),
        (
            checks::Sibling::Unreadable {
                path: at("/l/nats-server"),
                why: at("permission denied"),
            },
            "ctxloom-wiring-broker-missing",
        ),
    ];
    for (sibling, code) in cases {
        let row = checks::broker(&found(true, sibling));
        assert_eq!(row.status, Status::Fail, "{}", row.detail);
        assert!(row.detail.contains(code), "{code}: {}", row.detail);
        assert!(row.remedy.contains("just install"), "{}", row.remedy);
    }
}

/// Where the home runs no broker, a missing sibling is only said (nothing
/// needs it), and a sibling that is there but wrong is a warning.
#[test]
fn test_a_wrong_sibling_does_not_fail_where_the_broker_is_off() {
    let missing = checks::broker(&found(
        false,
        checks::Sibling::Missing {
            path: at("/l/nats-server"),
        },
    ));
    assert_eq!(missing.status, Status::Info);
    assert!(
        missing.detail.contains("daemon.broker is off"),
        "{}",
        missing.detail
    );
    let altered = checks::broker(&found(
        false,
        checks::Sibling::Altered {
            path: at("/l/nats-server"),
            found: at("aa"),
            expected: at("bb"),
        },
    ));
    assert_eq!(altered.status, Status::Warn);
}

fn engine_version_found(found: Result<&str, &str>) -> checks::Check {
    checks::engine_version(&checks::EngineVersionFindings {
        engine: "opencode".to_string(),
        pinned: "1.18.4".to_string(),
        found: found.map(str::to_string).map_err(str::to_string),
    })
}

/// A binary at the pinned version is an ok row.
#[test]
fn test_a_matching_engine_version_is_ok() {
    let row = engine_version_found(Ok("1.18.4"));
    assert_eq!(
        (row.check.as_str(), row.status),
        ("engine-version", Status::Ok)
    );
    assert!(row.detail.contains("1.18.4"), "{}", row.detail);
}

/// A binary at another version is a warning naming the code, the pinned version and the one found, never a failure.
#[test]
fn test_a_mismatched_engine_version_warns_with_the_launch_code() {
    let row = engine_version_found(Ok("1.0.0"));
    assert_eq!(row.status, Status::Warn);
    for want in ["engine-opencode-version-mismatch", "1.18.4", "1.0.0"] {
        assert!(row.detail.contains(want), "{want}: {}", row.detail);
    }
    assert!(!row.remedy.is_empty());
}

/// A version that cannot be read is its own warning, with its own code and the reason.
#[test]
fn test_an_unreadable_engine_version_warns_with_its_own_code() {
    let row = engine_version_found(Err("no such file"));
    assert_eq!(row.status, Status::Warn);
    for want in ["engine-opencode-version-unreadable", "no such file"] {
        assert!(row.detail.contains(want), "{want}: {}", row.detail);
    }
}
