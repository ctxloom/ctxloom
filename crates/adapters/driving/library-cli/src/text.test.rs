//! The text forms, held to Go's renderers (`internal/adapters/cli`: the
//! `render*` and `print*` functions named on each test) and the goldens of
//! `crates/root/bin/ctxloom/fixtures/golden`.

use library_application::{
    AgentRow, AgentShow, BundleList, BundleRow, ItemList, ItemRow, Notice, ProfileList, ProfileRow,
    ResolvedAgent, SkillList, SkillRow,
};

use super::*;

fn shown(write: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> String {
    let mut out = Vec::new();
    write(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn bundle(name: &str, fragments: u64, commands: u64, mcp: u64) -> BundleRow {
    BundleRow {
        commit: String::new(),
        name: name.to_string(),
        reference: format!("ctxloom+local:{name}"),
        path: String::new(),
        origin: String::new(),
        version: "1.2.0".to_string(),
        description: "demo bundle".to_string(),
        tags: vec!["sample".to_string()],
        fragment_count: fragments,
        command_count: commands,
        mcp_count: mcp,
        profile_count: 0,
        held: false,
    }
}

// bundle_list.go renderBundleList / bundleContentParts: one is singular, more
// are plural; golden bundle-list-text.
#[test]
fn test_the_bundle_listing_pluralizes_what_a_bundle_contains() {
    let list = BundleList {
        rows: vec![bundle("demo", 4, 1, 2), bundle("style", 1, 0, 0)],
        hint: String::new(),
    };
    let text = shown(|out| bundle_list(out, &list));
    assert!(text.starts_with("Installed bundles (2):\n\n  demo (v1.2.0)\n    demo bundle\n"));
    assert!(
        text.contains("    Contains: 4 fragments, 1 command, 2 MCP servers\n    Tags: sample\n")
    );
    assert!(text.contains("    Contains: 1 fragment\n"));
}

// bundle_list.go runBundleList had three empties, three words (goldens
// empty-bundle-list-text, emptybundles-bundle-list-text, noproject-...);
// owner ruling 2026-11-17: a project with no bundles directory is one with
// no bundles, so every empty listing says so, then its hint.
#[test]
fn test_an_empty_bundle_listing_says_no_bundles_then_its_hint() {
    let say = |hint: &str| {
        shown(|out| {
            bundle_list(
                out,
                &BundleList {
                    rows: Vec::new(),
                    hint: hint.to_string(),
                },
            )
        })
    };
    assert_eq!(
        say("Add remote bundles"),
        "No bundles installed.\nAdd remote bundles\n"
    );
    assert_eq!(
        say("No project here: run 'ctxloom init' to set one up with its default content."),
        "No bundles installed.\nNo project here: run 'ctxloom init' to set one up with its default content.\n"
    );
}

// item_list.go printItemInfos / listItems: grouped by bundle, tags in
// brackets; the empty forms (goldens fragment-list-text, empty-command-list-text).
#[test]
fn test_an_item_listing_groups_by_bundle_and_an_empty_one_says_so() {
    let row = |bundle: &str, name: &str, tags: &[&str]| ItemRow {
        name: name.to_string(),
        tags: tags.iter().map(ToString::to_string).collect(),
        bundle: bundle.to_string(),
        reference: String::new(),
        remote: String::new(),
        bundle_label: bundle.to_string(),
    };
    let list = ItemList {
        rows: vec![
            row("demo", "dist", &["sample", "x"]),
            row("demo", "golang", &[]),
            row("rules", "one", &[]),
        ],
        kind: "fragment".to_string(),
        bundle_filter: String::new(),
        total: 3,
        hint: String::new(),
    };
    assert_eq!(
        shown(|out| item_list(out, &list)),
        "Fragments (3):\n\n  demo:\n    - dist [sample, x]\n    - golang\n\n  rules:\n    - one\n"
    );
    let none = ItemList {
        rows: Vec::new(),
        kind: "command".to_string(),
        bundle_filter: String::new(),
        total: 0,
        hint: "the hint".to_string(),
    };
    assert_eq!(
        shown(|out| item_list(out, &none)),
        "No commands found.\nthe hint\n"
    );
    let filtered = ItemList {
        bundle_filter: "demo".to_string(),
        total: 4,
        ..none
    };
    assert_eq!(
        shown(|out| item_list(out, &filtered)),
        "No commands in bundle \"demo\" (4 commands exist in other bundles).\n"
    );
}

// skill_cmd.go printSkillList: the description, the file count, the tags.
#[test]
fn test_a_skill_listing_shows_description_files_and_tags() {
    let list = SkillList {
        rows: vec![SkillRow {
            name: "demo/reviewer".to_string(),
            display_name: String::new(),
            description: "SKILL-MARKER".to_string(),
            tags: vec!["sample".to_string(), "quality".to_string()],
            source: "demo".to_string(),
            file_count: 2,
        }],
        bundle_filter: String::new(),
        total: 1,
    };
    assert_eq!(
        shown(|out| skill_list(out, &list)),
        "Skills (1):\n\n  demo:\n    - demo/reviewer: SKILL-MARKER [2 file(s)] (sample, quality)\n"
    );
    let empty = SkillList {
        rows: Vec::new(),
        bundle_filter: "x".to_string(),
        total: 1,
    };
    assert!(shown(|out| skill_list(out, &empty)).starts_with("No skills found in bundle \"x\"."));
}

// profile.go renderProfileList: the default marker, the source bundle, the
// parents and the bundle count on one line.
#[test]
fn test_a_profile_listing_summarizes_each_profile() {
    let list = ProfileList {
        rows: vec![ProfileRow {
            entry: String::new(),
            name: "dev".to_string(),
            display_name: "dev".to_string(),
            description: "dev profile".to_string(),
            parents: vec!["base".to_string()],
            tags: Vec::new(),
            bundles: vec!["demo".to_string()],
            default: true,
            path: String::new(),
            is_remote: false,
            bundle: "ctxloom+local:project".to_string(),
        }],
        hint: String::new(),
    };
    assert_eq!(
        shown(|out| profile_list(out, &list)),
        "Profiles (1):\n  dev (default)\n    dev profile\n    from bundle: ctxloom+local:project, parents: base, 1 bundle\n"
    );
    // Divergence from Go (smoke 2026-11-19): one bundle is "1 bundle", more
    // are "<n> bundles".
    let mut two = list.clone();
    two.rows[0].bundles.push("more".to_string());
    assert!(
        shown(|out| profile_list(out, &two)).ends_with("parents: base, 2 bundles\n"),
        "{}",
        shown(|out| profile_list(out, &two))
    );
}

fn agent_row(engine: &str) -> AgentRow {
    AgentRow {
        session_home: String::new(),
        name: "dev".to_string(),
        engine: engine.to_string(),
        profiles: vec!["p1".to_string(), "p2".to_string()],
        runtime: "host".to_string(),
        driving: String::new(),
        env: Vec::new(),
        description: String::new(),
        engines: serde_json::json!({}),
        engine_lines: Vec::new(),
    }
}

fn line(engine: &str, line: &str, permissions: bool) -> library_application::EngineLine {
    library_application::EngineLine {
        engine: st(engine),
        line: st(line),
        permissions,
    }
}

// Ruling 67: the listing shows each engine block as the config holds it,
// `engines.<e>: {...}`; ruling 139: a block holding permissions says they are
// passed to that engine verbatim and unchecked. No neutral posture (134).
#[test]
fn test_an_agent_listing_shows_the_engine_blocks_in_the_config_s_shape() {
    let row = AgentRow {
        session_home: String::new(),
        engine_lines: vec![
            line(
                "claude-code",
                "engines.claude-code: {model: haiku, permissions: {defaultMode: plan}}",
                true,
            ),
            line("opencode", "engines.opencode: {effort: high}", false),
        ],
        ..agent_row("claude-code")
    };
    assert_eq!(
        shown(|out| agent_list(out, &[row])),
        "Agents (1):\n  dev (engine: claude-code)\n    profiles: p1, p2\n    runtime: host\n    engines.claude-code: {model: haiku, permissions: {defaultMode: plan}}\n      permissions passed to claude-code verbatim; ctxloom does not check it\n    engines.opencode: {effort: high}\n"
    );
}

// An agent's description is what it is for: the listing and the show say it.
#[test]
fn test_an_agent_listing_and_show_say_what_the_agent_is_for() {
    let row = AgentRow {
        description: st("Implements Rust changes test-first"),
        ..agent_row("claude-code")
    };
    assert!(shown(|out| agent_list(out, std::slice::from_ref(&row)))
        .contains("    description: Implements Rust changes test-first\n"));
    let show = AgentShow {
        definition: row,
        resolved: None,
        resolution_error: st("x"),
        requirements: Vec::new(),
        requirements_error: String::new(),
        not_carried: Vec::new(),
    };
    assert!(shown(|out| agent_show(out, &show))
        .contains("Description: Implements Rust changes test-first\n"));
}

// An agent show that did not resolve prints the blocks as written, and says
// of one with permissions that they are passed on unchecked.
#[test]
fn test_an_unresolved_agent_show_says_its_permissions_are_passed_verbatim() {
    let show = AgentShow {
        definition: AgentRow {
            session_home: String::new(),
            engine_lines: vec![line(
                "opencode",
                "engines.opencode: {permissions: {edit: deny}}",
                true,
            )],
            ..agent_row("opencode")
        },
        resolved: None,
        resolution_error: st("nope"),
        requirements: Vec::new(),
        requirements_error: String::new(),
        not_carried: Vec::new(),
    };
    let text = shown(|out| agent_show(out, &show));
    assert!(
        text.contains("engines.opencode: {permissions: {edit: deny}}\n  permissions passed to opencode verbatim; ctxloom does not check it\n"),
        "{text}"
    );
}

// Ruling 66: an env one layer said whole is said once; a merged one names
// each name's layer.
#[test]
fn test_an_agent_s_env_line_names_each_layer_when_they_differ() {
    use library_application::{EnvKey, EnvSetting};
    let key = |name: &str, source: &str| EnvKey {
        name: name.to_string(),
        source: source.to_string(),
        from: format!("env:{name}"),
    };
    let env = |keys: Vec<EnvKey>, source: &str| EnvSetting {
        value: keys.iter().map(|k| k.name.clone()).collect(),
        source: source.to_string(),
        keys,
    };
    assert_eq!(env_line(&env(Vec::new(), "default")), "env: none (default)");
    assert_eq!(
        env_line(&env(vec![key("A", "engine"), key("B", "engine")], "engine")),
        "env: A, B (engine)"
    );
    assert_eq!(
        env_line(&env(vec![key("A", "engine"), key("B", "agent")], "agent")),
        "env: A (engine), B (agent)"
    );
}

// agent.go renderAgentList: an agent with no engine says the project default.
#[test]
fn test_an_agent_listing_says_project_default_for_no_engine() {
    assert_eq!(
        shown(|out| agent_list(out, &[agent_row("")])),
        "Agents (1):\n  dev (engine: default)\n    profiles: p1, p2\n    runtime: host\n"
    );
    assert!(shown(|out| agent_list(out, &[])).starts_with("No agents defined.\n"));
}

// The capability-loss report: what the agent's engine cannot carry of its
// profiles, one line each, named by the engine.
#[test]
fn test_an_agent_show_names_what_its_engine_cannot_carry() {
    let show = AgentShow {
        definition: agent_row("opencode"),
        resolved: None,
        resolution_error: st("nope"),
        requirements: Vec::new(),
        requirements_error: String::new(),
        not_carried: vec![library_application::NotCarried {
            engine: st("opencode"),
            surface: st("hooks"),
            event: st("session_end"),
            reason: st("opencode has no native session_end event"),
        }],
    };
    let text = shown(|out| agent_show(out, &show));
    assert!(
        text.ends_with("Not carried by opencode:\n  - hooks: session_end (opencode has no native session_end event)\n"),
        "{text}"
    );
}

// agent.go renderAgentShow: a resolution that failed ends the view.
#[test]
fn test_agent_show_says_a_resolution_failed_and_carries_on() {
    let show = AgentShow {
        definition: agent_row("claude-code"),
        resolved: None,
        resolution_error: "agent \"dev\": compose profiles: nope".to_string(),
        requirements: Vec::new(),
        requirements_error: String::new(),
        not_carried: Vec::new(),
    };
    let text = shown(|out| agent_show(out, &show));
    assert!(text.starts_with(
        "Agent: dev\nEngine (declared): claude-code\nRuntime: host\nProfiles:\n  - p1\n  - p2\n"
    ));
    assert!(
        text.ends_with("Resolved engine: unavailable (agent \"dev\": compose profiles: nope)\n")
    );
    let resolved = AgentShow {
        resolved: Some(ResolvedAgent {
            name: "dev".to_string(),
            profiles: Vec::new(),
            engine: "mock".to_string(),
            settings: settings(Some("o1")),
            context: String::new(),
            fragments: vec!["a".to_string()],
            driving: String::new(),
            command: String::new(),
        }),
        resolution_error: String::new(),
        ..show
    };
    let text = shown(|out| agent_show(out, &resolved));
    assert!(text.contains("Resolved engine: mock (model: o1)\n"));
    assert!(!text.contains("Resolved permissions"));
    assert!(text.contains("Session home: session (default)\nComposed fragments: 1\n"));
}

// companion.go renderCompanionList: a name whose program is not on PATH says
// how to bring or drop it; one that is says so; a disabled one is marked;
// nothing is run to know.
#[test]
fn test_a_companion_whose_program_is_not_there_says_so() {
    use library_application::CompanionState;
    let rows = [
        library_application::CompanionRow {
            name: "acme".to_string(),
            program: "ctxloom-companion-acme".to_string(),
            exists: false,
            state: CompanionState::Enabled,
        },
        library_application::CompanionRow {
            name: "ltk".to_string(),
            program: "ltk".to_string(),
            exists: true,
            state: CompanionState::Disabled,
        },
    ];
    assert_eq!(
        shown(|out| companion_list(out, &rows)),
        "acme         ctxloom-companion-acme       NOT FOUND \u{2014} install ctxloom-companion-acme on PATH, or: ctxloom companion remove acme --yes\nltk          ltk                          found (disabled)\n"
    );
    assert_eq!(
        shown(|out| companion_list(out, &[])),
        "No companions registered.\nUse 'ctxloom companion add <name>' to register one.\n"
    );
}

fn st(s: &str) -> String {
    s.to_string()
}

fn sv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| st(s)).collect()
}

fn mcp_shown(notes: &str, installation: &str) -> library_application::ShownMcp {
    library_application::ShownMcp {
        command: st("srv"),
        args: sv(&["--a", "--b"]),
        env: [(st("K"), st("V"))].into_iter().collect(),
        notes: st(notes),
        installation: st(installation),
    }
}

fn bundle_shown() -> BundleShow {
    BundleShow {
        listing: BundleRow::default(),
        name: st("demo"),
        path: st("/p/bundle.yaml"),
        version: st("1.0.0"),
        author: st("Ann"),
        description: st("A demo"),
        tags: sv(&["x", "y"]),
        notes: st("bundle notes"),
        installation: String::new(),
        fragments: [(
            st("frag"),
            library_application::ShownFragment {
                tags: sv(&["t"]),
                preview: st("preview"),
                distilled: true,
                no_distill: false,
                premise: String::new(),
                stale: false,
            },
        )]
        .into_iter()
        .collect(),
        commands: [(
            st("cmd"),
            library_application::ShownCommand {
                tags: Vec::new(),
                description: st("does it"),
                preview: String::new(),
                distilled: false,
                no_distill: true,
                stale: false,
            },
        )]
        .into_iter()
        .collect(),
        mcp: [(st("srv"), mcp_shown("n1", "i1"))].into_iter().collect(),
        skills: Default::default(),
        profiles: Vec::new(),
        hooks: Vec::new(),
    }
}

// bundle_show.go renderBundleShow: every optional line appears when it has
// text, in order, and each publisher body is noted when it was altered.
#[test]
fn test_a_bundle_show_prints_every_part_it_has_in_order() {
    let mut notes = Notes(Vec::new());
    let text = shown(|out| bundle_show(out, &mut notes, &bundle_shown()));
    assert_eq!(
        text,
        "Bundle: demo\nVersion: 1.0.0\nAuthor: Ann\nDescription: A demo\nTags: x, y\nPath: /p/bundle.yaml\n\n\
MCP Servers (1):\n  - srv\n      Command: srv\n      Args: --a --b\n      Env:\n        K=V\n      Notes:\n        n1\n      Installation:\n        i1\n\n\
Fragments (1):\n  - frag [t] (distilled)\n      preview\n\n\
Commands (1):\n  - cmd (no_distill)\n      does it\n\n\
Notes:\n  bundle notes\n"
    );
    assert!(notes.0.is_empty());
}

#[test]
fn test_a_bundle_show_leaves_out_what_it_does_not_have() {
    let bare = BundleShow {
        listing: BundleRow::default(),
        name: st("bare"),
        path: st("/p/bundle.yaml"),
        version: String::new(),
        author: String::new(),
        description: String::new(),
        tags: Vec::new(),
        notes: String::new(),
        installation: String::new(),
        fragments: Default::default(),
        commands: Default::default(),
        mcp: [(
            st("plain"),
            library_application::ShownMcp {
                command: st("srv"),
                args: Vec::new(),
                env: Default::default(),
                notes: String::new(),
                installation: String::new(),
            },
        )]
        .into_iter()
        .collect(),
        skills: Default::default(),
        profiles: Vec::new(),
        hooks: Vec::new(),
    };
    let mut notes = Notes(Vec::new());
    assert_eq!(
        shown(|out| bundle_show(out, &mut notes, &bare)),
        "Bundle: bare\nPath: /p/bundle.yaml\n\nMCP Servers (1):\n  - plain\n      Command: srv\n\n"
    );
    let mut command_without_text = bundle_shown();
    command_without_text
        .commands
        .get_mut("cmd")
        .unwrap()
        .description = String::new();
    let text = shown(|out| bundle_show(out, &mut notes, &command_without_text));
    assert!(text.contains("  - cmd (no_distill)\n\nNotes:"));
}

#[test]
fn test_an_altered_publisher_body_is_noted_by_what_it_names() {
    let mut show = bundle_shown();
    show.notes = st("a\u{1b}b");
    show.mcp.get_mut("srv").unwrap().notes = st("n\u{7}");
    show.mcp.get_mut("srv").unwrap().installation = st("i\u{7}");
    let mut notes = Notes(Vec::new());
    let text = shown(|out| bundle_show(out, &mut notes, &show));
    assert!(text.contains("        n\u{27e8}U+0007\u{27e9}\n"));
    assert_eq!(notes.0.len(), 3);
    for (note, named) in notes
        .0
        .iter()
        .zip(["srv notes", "srv installation", "demo notes"])
    {
        assert!(
            matches!(note, Notice::BodyEscaped { reference, .. } if reference == named),
            "{named}: {note:?}"
        );
    }
}

// bundle_view.go: an item collapses runs of blank lines, a whole bundle dump
// does not.
#[test]
fn test_a_view_collapses_blank_runs_only_for_one_item() {
    let content = "a\n\n\n\n\n\n\nb\n";
    let view = |item| BundleView {
        viewed: Default::default(),
        bundle: st("demo"),
        path: String::new(),
        distilled: false,
        content: st(content),
        item,
    };
    let mut notes = Notes(Vec::new());
    let one = shown(|out| bundle_view(out, &mut notes, &view(true), "demo#x"));
    assert_eq!(one, "a\n\n\n\nb\n");
    assert_eq!(notes.0.len(), 1);
    assert!(matches!(
        &notes.0[0],
        Notice::BodyCollapsed { count: 3, .. }
    ));
    let mut notes = Notes(Vec::new());
    let all = shown(|out| bundle_view(out, &mut notes, &view(false), "demo"));
    assert_eq!(all, "a\n\n\n\n\n\n\nb\n");
    assert!(notes.0.is_empty());
}

// item_show.go: the distilled marker, the name, then the body.
#[test]
fn test_an_item_show_prints_its_marker_name_and_body() {
    let show = |distilled| ItemShow {
        bundle: String::new(),
        name: st("golang"),
        reference: st("demo#fragments/golang"),
        content: st("BODY\n\n\n\n\n\n\nEND"),
        distilled,
        state: library_application::DistilledState::None,
    };
    let mut notes = Notes(Vec::new());
    assert_eq!(
        shown(|out| item_show(out, &mut notes, &show(false))),
        "golang\n\nBODY\n\n\n\nEND\n"
    );
    assert_eq!(notes.0.len(), 1);
    assert_eq!(
        shown(|out| item_show(out, &mut notes, &show(true))),
        "# (distilled version)\ngolang\n\nBODY\n\n\n\nEND\n"
    );
}

// S51: a distilled form that no longer matches its source is said, with the
// command that distills it again.
#[test]
fn test_an_item_show_says_a_stale_distilled_form() {
    let show = |reference: &str, state| ItemShow {
        bundle: String::new(),
        name: st("x"),
        reference: st(reference),
        content: st("BODY"),
        distilled: false,
        state,
    };
    use library_application::DistilledState::{Fresh, Stale};
    for (reference, state, said) in [
        (
            "demo#fragments/x",
            Stale,
            Some("library-application-notice-distilled-stale kind=fragment reference=demo#fragments/x"),
        ),
        (
            "demo#commands/x",
            Stale,
            Some("library-application-notice-distilled-stale kind=command reference=demo#commands/x"),
        ),
        ("demo#fragments/x", Fresh, None),
    ] {
        let mut notes = Notes(Vec::new());
        assert_eq!(
            shown(|out| item_show(out, &mut notes, &show(reference, state))),
            "x\n\nBODY\n"
        );
        assert_eq!(
            notes
                .0
                .iter()
                .find(|n| matches!(n, Notice::DistilledStale { .. }))
                .map(ToString::to_string)
                .as_deref(),
            said
        );
    }
}

// premises.go: the instruction alone when nothing is premised; otherwise a
// line per fragment.
#[test]
fn test_the_premises_print_the_instruction_then_a_line_each() {
    let none = Premises {
        instruction: st("INSTRUCTION"),
        fragments: Vec::new(),
    };
    assert_eq!(shown(|out| premises(out, &none)), "INSTRUCTION\n");
    let some = Premises {
        instruction: st("INSTRUCTION"),
        fragments: vec![library_application::PremiseRow {
            name: st("b#fragments/x"),
            premise: st("when x"),
        }],
    };
    assert_eq!(
        shown(|out| premises(out, &some)),
        "INSTRUCTION\n- b#fragments/x: when x\n"
    );
}

fn skill_shown() -> SkillShow {
    SkillShow {
        name: st("rev"),
        bundle: st("demo"),
        description: st("Reviews"),
        license: st("MIT"),
        compatibility: st("any"),
        allowed_tools: sv(&["Read", "Grep"]),
        body: st("SKILL\n"),
        files: vec![library_application::SkillFileRow {
            path: st("SKILL.md"),
            sha256: st("sha256:ab"),
            mode: st("0644"),
        }],
    }
}

// skill_show.go: the optional frontmatter lines, the body, the manifest.
#[test]
fn test_a_skill_show_prints_its_frontmatter_body_and_manifest() {
    let mut notes = Notes(Vec::new());
    assert_eq!(
        shown(|out| skill_show(out, &mut notes, &skill_shown())),
        "demo#skills/rev\n\ndescription: Reviews\nlicense: MIT\ncompatibility: any\nallowed-tools: Read, Grep\n\nSKILL\n\nFiles (1):\n  0644  sha256:ab  SKILL.md\n"
    );
    let bare = SkillShow {
        license: String::new(),
        compatibility: String::new(),
        allowed_tools: Vec::new(),
        ..skill_shown()
    };
    assert_eq!(
        shown(|out| skill_show(out, &mut notes, &bare)),
        "demo#skills/rev\n\ndescription: Reviews\n\nSKILL\n\nFiles (1):\n  0644  sha256:ab  SKILL.md\n"
    );
}

#[test]
fn test_a_skill_listing_says_why_it_is_empty() {
    let say = |filter: &str, total: usize| {
        shown(|out| {
            skill_list(
                out,
                &SkillList {
                    rows: Vec::new(),
                    bundle_filter: st(filter),
                    total,
                },
            )
        })
    };
    assert!(say("demo", 2)
        .starts_with("No skills found in bundle \"demo\".\nSkills exist in other bundles"));
    assert_eq!(
        say("demo", 0),
        "No skills found.\nCreate one with: ctxloom bundle skill create <bundle> <name>\n"
    );
    assert_eq!(
        say("", 3),
        "No skills found.\nCreate one with: ctxloom bundle skill create <bundle> <name>\n"
    );
}

#[test]
fn test_a_skill_row_without_a_description_or_tags_is_just_its_name_and_files() {
    let list = SkillList {
        rows: vec![SkillRow {
            name: st("demo/a"),
            display_name: String::new(),
            description: String::new(),
            tags: Vec::new(),
            source: st("demo"),
            file_count: 2,
        }],
        bundle_filter: String::new(),
        total: 1,
    };
    assert_eq!(
        shown(|out| skill_list(out, &list)),
        "Skills (1):\n\n  demo:\n    - demo/a [2 file(s)]\n"
    );
}

fn profile_shown() -> ProfileShow {
    ProfileShow {
        entry: String::new(),
        name: st("dev"),
        description: st("Dev"),
        parents: sv(&["base"]),
        tags: sv(&["t"]),
        bundles: sv(&["demo"]),
        variables: [(st("k"), st("v"))].into_iter().collect(),
        exclude_fragments: sv(&["f"]),
        exclude_mcp: sv(&["m"]),
        path: st("/p/dev.yaml"),
        bundle: st("proj"),
        default: true,
        select_tags: Vec::new(),
        fragments: Vec::new(),
        hooks: Default::default(),
        deny_tools: Vec::new(),
    }
}

// step 10a U2 (owner ruling 2026-11-17): a profile's fragments, selecting
// tags, denied tools and hooks print too, each hook on one line in YAML's
// flow form under its document path, keys sorted
#[test]
fn test_a_profile_show_prints_its_fragments_selecting_tags_denied_tools_and_hooks() {
    use library_application::{FragmentRef, Hook};
    let mut hooks = library_application::ProfileHooks::default();
    hooks.unified.insert(
        st("pre_tool"),
        vec![Hook {
            event: st("pre_tool"),
            name: st("0"),
            kind: st("command"),
            command: st("lint"),
            args: sv(&["--fix"]),
            timeout: 5,
            ..Hook::default()
        }],
    );
    hooks.ext.entry(st("claude-code")).or_default().insert(
        st("Notification"),
        vec![Hook {
            command: st("ping"),
            is_async: true,
            order: Some(1),
            ..Hook::default()
        }],
    );
    let full = ProfileShow {
        select_tags: sv(&["go"]),
        fragments: vec![
            FragmentRef {
                name: st("plain"),
                priority: 0,
            },
            FragmentRef {
                name: st("demo#fragments/pri"),
                priority: 3,
            },
        ],
        hooks,
        deny_tools: sv(&["Bash"]),
        ..profile_shown()
    };
    assert_eq!(
        shown(|out| profile_show(out, &full)),
        "Profile: dev\nPath: /p/dev.yaml\nBundle: proj\nDefault: yes\nDescription: Dev\nParents:\n  - base\nBundles:\n  - demo\nFragments:\n  - plain\n  - demo#fragments/pri (priority 3)\nTags:\n  - t\nSelect tags:\n  - go\nVariables:\n  k: v\nExcluded fragments:\n  - f\nExcluded MCP servers:\n  - m\nDenied tools:\n  - Bash\nHooks:\n  unified.pre_tool:\n    - {args: [--fix], command: lint, timeout: 5, type: command}\n  ext.claude-code.Notification:\n    - {async: true, command: ping, order: 1}\n"
    );
}

// profile_show.go: every section when it has entries.
#[test]
fn test_a_profile_show_prints_every_section_it_has() {
    assert_eq!(
        shown(|out| profile_show(out, &profile_shown())),
        "Profile: dev\nPath: /p/dev.yaml\nBundle: proj\nDefault: yes\nDescription: Dev\nParents:\n  - base\nBundles:\n  - demo\nTags:\n  - t\nVariables:\n  k: v\nExcluded fragments:\n  - f\nExcluded MCP servers:\n  - m\n"
    );
    let bare = ProfileShow {
        description: String::new(),
        parents: Vec::new(),
        tags: Vec::new(),
        bundles: Vec::new(),
        variables: Default::default(),
        exclude_fragments: Vec::new(),
        exclude_mcp: Vec::new(),
        bundle: String::new(),
        default: false,
        ..profile_shown()
    };
    assert_eq!(
        shown(|out| profile_show(out, &bare)),
        "Profile: dev\nPath: /p/dev.yaml\n"
    );
}

// agent_show.go: a resolved agent says no headless posture (ruling 134: ctxloom
// has none of its own).
#[test]
fn test_an_agent_show_prints_no_posture() {
    use library_application::{Requirement, RequirementSource, ResolvedAgent};
    let show = AgentShow {
        definition: agent_row("claude-code"),
        resolved: Some(ResolvedAgent {
            name: st("dev"),
            profiles: Vec::new(),
            engine: st("claude-code"),
            settings: settings(None),
            context: String::new(),
            fragments: sv(&["a", "b"]),
            driving: String::new(),
            command: String::new(),
        }),
        resolution_error: String::new(),
        requirements: vec![Requirement {
            command: st("tree-sitter"),
            sources: vec![RequirementSource {
                kind: st("mcp"),
                reference: st("ts"),
            }],
        }],
        requirements_error: String::new(),
        not_carried: Vec::new(),
    };
    let text = shown(|out| agent_show(out, &show));
    assert!(text.contains(
        "Resolved engine: claude-code\nSession home: session (default)\nComposed fragments: 2\nRequires:\n  - tree-sitter (mcp ts)\n"
    ));
    assert!(!text.contains("Headless posture"));
    assert!(!text.contains("Resolved permissions"));
    assert!(!text.contains("Resolved config home"));
    let failing = AgentShow {
        requirements_error: st("boom"),
        ..show
    };
    assert!(shown(|out| agent_show(out, &failing)).ends_with("Requires: unavailable (boom)\n"));
}

fn mcp_entry(served_by: &str, url: &str, args: &[&str]) -> library_application::McpRow {
    library_application::McpRow {
        name: st("srv"),
        command: st("cmd"),
        args: sv(args),
        env: [(st("K"), st("V"))].into_iter().collect(),
        url: st(url),
        served_by: st(served_by),
        source: st("ctxloom+local:demo"),
        notes: String::new(),
        installation: String::new(),
    }
}

// mcp_show.go: the session's endpoint, a URL, or a command with its args.
#[test]
fn test_an_mcp_server_shows_how_it_is_reached() {
    let show = |entry| McpShow {
        name: st("srv"),
        found: true,
        entries: vec![entry],
    };
    assert_eq!(
        shown(|out| mcp_show(out, &show(mcp_entry("session-endpoint", "", &[])))),
        "MCP Server: srv\nBundle: ctxloom+local:demo\nServed by: the running session's endpoint\nEnvironment:\n  K=V\n"
    );
    assert_eq!(
        shown(|out| mcp_show(out, &show(mcp_entry("", "https://x/y", &["ignored"])))),
        "MCP Server: srv\nBundle: ctxloom+local:demo\nURL: https://x/y\nEnvironment:\n  K=V\n"
    );
    assert_eq!(
        shown(|out| mcp_show(out, &show(mcp_entry("", "", &["--a", "--b"])))),
        "MCP Server: srv\nBundle: ctxloom+local:demo\nCommand: cmd\nArgs: --a --b\nEnvironment:\n  K=V\n"
    );
    let mut bare = mcp_entry("", "", &[]);
    bare.env = Default::default();
    assert_eq!(
        shown(|out| mcp_show(out, &show(bare))),
        "MCP Server: srv\nBundle: ctxloom+local:demo\nCommand: cmd\n"
    );
}

#[test]
fn test_the_mcp_listing_names_each_server_and_says_when_there_are_none() {
    let row = |served_by: &str, url: &str| library_application::McpListRow {
        name: st("srv"),
        command: st("cmd"),
        args: sv(&["--a"]),
        url: st(url),
        served_by: st(served_by),
        source: st("demo"),
    };
    let list = McpList {
        servers: vec![
            row("", ""),
            row("session-endpoint", ""),
            row("", "https://x"),
        ],
    };
    assert_eq!(
        shown(|out| mcp_list(out, &list)),
        "MCP Servers:\n  srv\n    Command: cmd\n    Args: --a\n    Bundle: demo\n  srv\n    Served by: the running session's endpoint\n    Bundle: demo\n  srv\n    URL: https://x\n    Bundle: demo\n"
    );
    assert!(shown(|out| mcp_list(
        out,
        &McpList {
            servers: Vec::new()
        }
    ))
    .starts_with("No MCP servers registered.\n\nMCP servers ship in bundles"));
}

fn hit(kind: &str, tags: &[&str], source: &str) -> library_application::SearchHit {
    library_application::SearchHit {
        kind: st(kind),
        name: st("n"),
        tags: sv(tags),
        source: st(source),
        r#match: st("name"),
        located: None,
    }
}

// search.go: hits grouped by kind in a fixed order; tags and source when set.
#[test]
fn test_search_results_group_by_kind_and_show_tags_and_source() {
    let results = SearchResults {
        query: st("n"),
        local: vec![
            hit("mcp_server", &[], ""),
            hit("fragment", &["a", "b"], "demo"),
            hit("fragment", &[], ""),
            hit("skill", &[], "demo"),
            hit("profile", &["t"], ""),
            hit("command", &[], ""),
        ],
        remote: Vec::new(),
        count: 6,
        hidden_local: 0,
    };
    assert_eq!(
        shown(|out| search(out, &results)),
        "Results (6):\n\nFragments:\n  - n [a, b] (demo)\n  - n\nCommands:\n  - n\nSkills:\n  - n (demo)\nProfiles:\n  - n [t]\nMCP Servers:\n  - n\n"
    );
    let none = SearchResults {
        count: 0,
        local: Vec::new(),
        ..results
    };
    assert_eq!(shown(|out| search(out, &none)), "No results found.\n");
}

fn plan() -> DryRun {
    DryRun {
        agent: st("dev"),
        workspace: st("worktree"),
        runtime: st("host"),
        engine: st("claude-code"),
        profiles: sv(&["p"]),
        fragments: sv(&["f1", "f2"]),
        context: st("CTX"),
        tokens: 7,
        prompt: st("go"),
        findings: Vec::new(),
        axes: (st("worktree"), st("host")),
        model: String::new(),
        effort: String::new(),
        permissions: None,
        drive: Default::default(),
        settings: None,
        settings_agent: st("dev"),
        surfaces: Default::default(),
        untrusted: Vec::new(),
        dotenv: Default::default(),
    }
}

// dry_run.go: the sections, with a word for each that is empty.
#[test]
fn test_a_dry_run_prints_its_sections_and_names_the_empty_ones() {
    assert_eq!(
        shown(|out| dry_run(out, &plan())),
        "=== Agent ===\ndev (workspace: worktree, runtime: host)\n=== Engine ===\nclaude-code\n\n=== Profiles ===\n  p\n\n=== Fragments Loaded ===\n  f1\n  f2\n\n=== Assembled Context (~7 tokens) ===\nCTX\n\n=== Prompt ===\ngo\n"
    );
    let empty = DryRun {
        agent: String::new(),
        profiles: Vec::new(),
        fragments: Vec::new(),
        context: String::new(),
        prompt: String::new(),
        ..plan()
    };
    assert_eq!(
        shown(|out| dry_run(out, &empty)),
        "=== Engine ===\nclaude-code\n\n=== Profiles ===\n(no profiles)\n\n=== Fragments Loaded ===\n(no fragments)\n\n=== Assembled Context (~7 tokens) ===\n(no context)\n\n=== Prompt ===\n(interactive mode)\n"
    );
}

// Ruling 72: a dry run's text shows each setting the run takes with the
// place in the config that said it, as the JSON's `settings` does (by word):
// an agent's block, the agent, the engine block, the top level, or nothing.
#[test]
#[allow(clippy::too_many_lines)]
fn test_a_dry_run_shows_each_setting_with_the_place_that_said_it() {
    use library_application::{EnvKey, EnvSetting, RuntimeSetting, SourcedValue};
    let settings = library_application::AgentSettings {
        model: SourcedValue {
            value: Some(st("sonnet")),
            source: "agent".to_string(),
        },
        effort: SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        permissions: library_application::PermissionsSetting {
            value: Some(serde_json::json!({"defaultMode": "acceptEdits"})),
            source: "default".to_string(),
            line: st("{defaultMode: acceptEdits}"),
        },
        runtime: RuntimeSetting {
            value: st("host"),
            source: "agent".to_string(),
            overrides: Some(st("container-rootless")),
            overrides_source: Some("engine".to_string()),
            change: Some("weakens"),
        },
        session_home: library_application::SourcedValue {
            value: "session".to_string(),
            source: "default".to_string(),
        },
        session_home_by_agent: false,
        approval_timeout: library_application::SourcedValue {
            value: "5m".to_string(),
            source: "default".to_string(),
        },
        env: EnvSetting {
            value: sv(&["HTTPS_PROXY", "ALPHA"]),
            source: "agent".to_string(),
            keys: vec![
                EnvKey {
                    name: st("HTTPS_PROXY"),
                    source: "engine".to_string(),
                    from: st("env:HTTPS_PROXY"),
                },
                EnvKey {
                    name: st("ALPHA"),
                    source: "agent".to_string(),
                    from: st("env:ALPHA"),
                },
            ],
        },
    };
    let shown_plan = shown(|out| {
        dry_run(
            out,
            &DryRun {
                settings: Some(settings.clone()),
                ..plan()
            },
        )
    });
    assert!(
        shown_plan.starts_with(concat!(
            "=== Agent ===\ndev (workspace: worktree, runtime: host)\n=== Engine ===\nclaude-code\n",
            "\n=== Settings ===\n",
            "  model        sonnet  (agents.dev.engines.claude-code)\n",
            "  effort       engine default, no flag passed  (default)\n",
            "  permissions  {defaultMode: acceptEdits}  (default)\n",
            "               passed to claude-code verbatim; ctxloom does not check it\n",
            "  runtime      host  (agents.dev; replaces engines.claude-code container-rootless: weakens isolation)\n",
            "  session_home  session  (default)\n",
            "  approval_timeout  5m  (default)\n",
            "  env          HTTPS_PROXY (from env:HTTPS_PROXY)  (engines.claude-code), ALPHA (from env:ALPHA)  (agents.dev)\n",
            "\n=== Profiles ===\n",
        )),
        "{shown_plan}"
    );
    // the top level and an empty env
    let project = library_application::AgentSettings {
        runtime: RuntimeSetting {
            value: st("container-rootless"),
            source: "project".to_string(),
            overrides: None,
            overrides_source: None,
            change: None,
        },
        env: EnvSetting {
            value: Vec::new(),
            source: "default".to_string(),
            keys: Vec::new(),
        },
        ..settings
    };
    let shown_plan = shown(|out| {
        dry_run(
            out,
            &DryRun {
                settings: Some(project),
                ..plan()
            },
        )
    });
    assert!(
        shown_plan.contains(
            "  runtime      container-rootless  (runtime)\n  session_home  session  (default)\n  approval_timeout  5m  (default)\n  env          none  (default)\n"
        ),
        "{shown_plan}"
    );
}

// hand-test 2026-11-10: a run with no --agent takes the default agent's
// settings, and each is said at its full place, `agents.<name>`, not `agents.`
// (ruling 72).
#[test]
fn test_a_dry_run_of_the_default_agent_names_its_place_in_full() {
    use library_application::{EnvSetting, RuntimeSetting, SourcedValue};
    let settings = library_application::AgentSettings {
        model: SourcedValue {
            value: Some(st("sonnet")),
            source: "agent".to_string(),
        },
        effort: SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        permissions: library_application::PermissionsSetting {
            value: Some(serde_json::json!({"defaultMode": "acceptEdits"})),
            source: "default".to_string(),
            line: st("{defaultMode: acceptEdits}"),
        },
        runtime: RuntimeSetting {
            value: st("host"),
            source: "agent".to_string(),
            overrides: None,
            overrides_source: None,
            change: None,
        },
        session_home: library_application::SourcedValue {
            value: "session".to_string(),
            source: "default".to_string(),
        },
        session_home_by_agent: false,
        approval_timeout: library_application::SourcedValue {
            value: "5m".to_string(),
            source: "default".to_string(),
        },
        env: EnvSetting {
            value: Vec::new(),
            source: "default".to_string(),
            keys: Vec::new(),
        },
    };
    let shown_plan = shown(|out| {
        dry_run(
            out,
            &DryRun {
                agent: String::new(),
                settings_agent: st("default"),
                settings: Some(settings),
                ..plan()
            },
        )
    });
    assert!(
        shown_plan.contains("  model        sonnet  (agents.default.engines.claude-code)\n"),
        "{shown_plan}"
    );
    assert!(
        shown_plan.contains("  runtime      host  (agents.default)\n"),
        "{shown_plan}"
    );
    assert!(!shown_plan.contains("(agents.)"), "{shown_plan}");
    assert!(!shown_plan.contains("=== Agent ==="), "{shown_plan}");
}

// Owner rulings 135, 137, 139: the dry run, `engine show` and `agent show`
// print the permissions document as written (flow form), from where it was
// said, and the line that ctxloom passes it to the engine verbatim and checks
// nothing; with none, they say nothing is passed (and no such line).
#[test]
fn test_a_permissions_document_is_shown_as_written_and_said_unchecked() {
    use library_application::{EnvSetting, PermissionsSetting, RuntimeSetting, SourcedValue};
    let settings = |line: Option<&str>, source: &str| library_application::AgentSettings {
        model: SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        effort: SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        permissions: PermissionsSetting {
            value: line.map(|_| serde_json::json!({"any": "thing"})),
            source: source.to_string(),
            line: line.map(ToString::to_string).unwrap_or_default(),
        },
        runtime: RuntimeSetting {
            value: st("host"),
            source: "default".to_string(),
            overrides: None,
            overrides_source: None,
            change: None,
        },
        session_home: library_application::SourcedValue {
            value: "session".to_string(),
            source: "default".to_string(),
        },
        session_home_by_agent: false,
        approval_timeout: library_application::SourcedValue {
            value: "5m".to_string(),
            source: "default".to_string(),
        },
        env: EnvSetting {
            value: Vec::new(),
            source: "default".to_string(),
            keys: Vec::new(),
        },
    };
    let on = |engine: &str, s: library_application::AgentSettings| {
        shown(|out| {
            dry_run(
                out,
                &DryRun {
                    engine: st(engine),
                    settings: Some(s),
                    ..plan()
                },
            )
        })
    };
    let claude = on(
        "claude-code",
        settings(Some("{defaultMode: acceptEdits}"), "default"),
    );
    assert!(
        claude.contains("  permissions  {defaultMode: acceptEdits}  (default)\n               passed to claude-code verbatim; ctxloom does not check it\n"),
        "{claude}"
    );
    let opencode = on("opencode", settings(Some("{edit: deny}"), "agent"));
    assert!(
        opencode.contains("  permissions  {edit: deny}  (agents.dev.engines.opencode)\n               passed to opencode verbatim; ctxloom does not check it\n"),
        "{opencode}"
    );
    let unset = on("opencode", settings(None, "default"));
    assert!(
        unset.contains("  permissions  none, nothing passed  (default)\n"),
        "{unset}"
    );
    assert!(!unset.contains("verbatim"), "{unset}");
    let engine = shown(|out| {
        settings_lines(
            out,
            &settings(Some("{defaultMode: plan}"), "agent"),
            "claude-code",
            "      ",
        )
    });
    assert!(
        engine.contains("      permissions: {defaultMode: plan} (agent)\n        passed to claude-code verbatim; ctxloom does not check it\n"),
        "{engine}"
    );
    let agent = shown(|out| settings_lines(out, &settings(None, "default"), "opencode", ""));
    assert!(
        agent.contains("Permissions: none, nothing passed (default)\n"),
        "{agent}"
    );
    assert!(!agent.contains("verbatim"), "{agent}");
}

fn found(remote: &str, name: &str, tags: &[&str]) -> library_application::RemoteFound {
    library_application::RemoteFound {
        remote: remote.to_string(),
        name: name.to_string(),
        kind: "bundle".to_string(),
        tags: tags.iter().map(ToString::to_string).collect(),
        description: String::new(),
        author: String::new(),
        pull_ref: String::new(),
    }
}

fn remote_only(hits: Vec<library_application::RemoteFound>) -> library_application::SearchResults {
    library_application::SearchResults {
        query: "q".to_string(),
        local: Vec::new(),
        count: hits.len() as u64,
        remote: hits,
        hidden_local: 0,
    }
}

// The remote table: columns as wide as the widest entry, tags cut at twenty
// characters.
#[test]
fn test_remote_search_results_are_a_table_as_wide_as_its_entries() {
    let results = remote_only(vec![
        found("origin", "kit", &["go", "tdd"]),
        found(
            "a-longer-remote",
            "a-longer-bundle-name",
            &["exactly-twenty-chars"],
        ),
        found("o", "n", &["exactly-twenty-one-chr"]),
    ]);
    let table = "Remote:\n  Type     \u{2502} Remote          \u{2502} Name                 \u{2502} Tags\n  \u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n  bundle   \u{2502} origin          \u{2502} kit                  \u{2502} go, tdd\n  bundle   \u{2502} a-longer-remote \u{2502} a-longer-bundle-name \u{2502} exactly-twenty-chars\n  bundle   \u{2502} o               \u{2502} n                    \u{2502} exactly-twenty-on...\n\nUse one: add its ref to a profile (ctxloom profile create/modify), then ctxloom deps pull\n";
    assert_eq!(
        shown(|out| search(out, &results)),
        format!("Results (3):\n\n{table}")
    );
    let mixed = SearchResults {
        local: vec![hit("fragment", &[], "")],
        count: 4,
        ..results
    };
    assert_eq!(
        shown(|out| search(out, &mixed)),
        format!("Results (4):\n\nFragments:\n  - n\n\n{table}")
    );
}

#[test]
fn test_local_results_alone_have_no_remote_section() {
    let results = SearchResults {
        query: st("n"),
        local: vec![hit("fragment", &[], "")],
        remote: Vec::new(),
        count: 1,
        hidden_local: 0,
    };
    assert_eq!(
        shown(|out| search(out, &results)),
        "Results (1):\n\nFragments:\n  - n\n"
    );
}

// Columns are counted in terminal width, so a wide character takes two.
#[test]
fn test_the_remote_table_aligns_wide_characters_by_display_width() {
    let results = remote_only(vec![found("origin", "\u{65e5}\u{672c}", &[])]);
    let shown = shown(|out| search(out, &results));
    assert!(
        shown.contains("bundle   \u{2502} origin \u{2502} \u{65e5}\u{672c} \u{2502} \n"),
        "{shown}"
    );
}

/// An agent's settings as `agent show` resolves them: the model as given,
/// the rest on their defaults.
fn settings(model: Option<&str>) -> library_application::AgentSettings {
    use library_application::{AgentSettings, RuntimeSetting, SourcedValue};
    AgentSettings {
        model: SourcedValue {
            value: model.map(ToString::to_string),
            source: if model.is_some() { "agent" } else { "default" }.to_string(),
        },
        effort: SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        permissions: library_application::PermissionsSetting {
            value: None,
            source: "default".to_string(),
            line: String::new(),
        },
        runtime: RuntimeSetting {
            value: "host".to_string(),
            source: "default".to_string(),
            overrides: None,
            overrides_source: None,
            change: None,
        },
        session_home: library_application::SourcedValue {
            value: "session".to_string(),
            source: "default".to_string(),
        },
        session_home_by_agent: false,
        approval_timeout: library_application::SourcedValue {
            value: "5m".to_string(),
            source: "default".to_string(),
        },
        env: library_application::EnvSetting {
            value: Vec::new(),
            source: "default".to_string(),
            keys: Vec::new(),
        },
    }
}

// Owner rulings 110, 111, 127: a built-in bundle is labelled `[built-in]`.
#[test]
fn test_a_built_in_bundle_is_listed_under_its_origin() {
    let list = BundleList {
        rows: vec![BundleRow {
            origin: "ctxloom/builtin".to_string(),
            ..bundle("testing", 3, 0, 0)
        }],
        hint: String::new(),
    };
    let mut out = Vec::new();
    bundle_list(&mut out, &list).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("  testing (v1.2.0) [built-in]\n"), "{text}");
}

// OD-41 (D16): the dry run's Settings name the engine block that said an
// approval_timeout, as written.
#[test]
fn test_a_dry_runs_settings_name_the_engine_block_of_its_approval_timeout() {
    let said = library_application::AgentSettings {
        approval_timeout: library_application::SourcedValue {
            value: st("now"),
            source: "engine".to_string(),
        },
        ..settings(None)
    };
    let shown_plan = shown(|out| {
        dry_run(
            out,
            &DryRun {
                settings: Some(said),
                ..plan()
            },
        )
    });
    assert!(
        shown_plan.contains("\n  approval_timeout  now  (engines.claude-code)\n"),
        "{shown_plan}"
    );
}

// Step 10a U2 (D10): `bundle list` from the daemon's message alone reads as
// the view's text did: each bundle by its catalog name, the built-in one
// marked, and an empty listing's hint a project's or none's.
#[test]
fn test_bundle_list_from_the_daemon_s_message() {
    use daemon_proto::v1;
    let listed = v1::ListBundlesResponse {
        bundles: vec![
            v1::Bundle {
                name: "projects/p/bundles/ctxloom".to_string(),
                origin: v1::bundle::Origin::Builtin as i32,
                version: "1.0.0".to_string(),
                command_count: 2,
                ..v1::Bundle::default()
            },
            v1::Bundle {
                name: "projects/p/remotes/acme/bundles/rules".to_string(),
                origin: v1::bundle::Origin::Remote as i32,
                fragment_count: 1,
                tags: vec!["team".to_string()],
                ..v1::Bundle::default()
            },
        ],
        next_page_token: String::new(),
    };
    let mut out = Vec::new();
    super::bundles(&mut out, &listed, true).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        text,
        "Installed bundles (2):\n\n  ctxloom (v1.0.0) [built-in]\n    Contains: 2 commands\n\n  acme/rules\n    Contains: 1 fragment\n    Tags: team\n\n"
    );
    for (in_project, hint) in [
        (true, library_application::LISTING_HINT),
        (false, library_application::NO_PROJECT_HINT),
    ] {
        let mut out = Vec::new();
        super::bundles(&mut out, &v1::ListBundlesResponse::default(), in_project).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("No bundles installed.\n{hint}\n")
        );
    }
}
