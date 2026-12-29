//! What the application answers in the corners the scenario tests leave:
//! each test names the Go behaviour (a Gherkin scenario, a Go test, or a
//! golden of `crates/root/bin/ctxloom-acceptance/fixtures/golden`) it holds.

use crate::bundles::library_preview;
use crate::fakes::{plain, Setup, CONFIG, ENVELOPE};
use crate::{AppError, ItemKind, Notice, SearchRequest};

fn ok<T>(outcome: crate::Outcome<T>) -> T {
    match outcome.result {
        Ok(value) => value,
        Err(e) => panic!("{e:?}"),
    }
}

fn with<'a>(
    bundles: &'a [(&'a str, &'a [(&'a str, &'a str)])],
    layers: &'a [&'a str],
) -> Setup<'a> {
    Setup {
        bundles,
        layers,
        ..Setup::default()
    }
}

/// environment.md: CTXLOOM_DEGRADED=1 (exactly) degrades; nothing else does.
#[test]
fn test_degraded_by_environment_means_ctxloom_degraded_is_one() {
    let on = Setup {
        environ: &[("CTXLOOM_DEGRADED", "1")],
        ..Setup::default()
    }
    .library();
    assert!(on.degraded_by_environment());
    for environ in [
        &[("CTXLOOM_DEGRADED", "0")][..],
        &[("CTXLOOM_DEGRADED", "")][..],
        &[("OTHER", "1")][..],
        &[][..],
    ] {
        let off = Setup {
            environ,
            ..Setup::default()
        }
        .library();
        assert!(!off.degraded_by_environment(), "{environ:?}");
    }
}

/// fault_tolerance.feature: CTXLOOM_DEGRADED=1 is --degraded, so an unknown
/// config key warns instead of refusing.
#[test]
fn test_the_environment_degrades_a_run_like_the_flag() {
    let layers = ["schema_version: 9\nzzz: 1\n"];
    let strict = with(&[], &layers).library();
    assert!(strict.bundle_list(&plain()).result.is_err());
    let degraded = Setup {
        environ: &[("CTXLOOM_DEGRADED", "1")],
        ..with(&[], &layers)
    }
    .library();
    assert!(degraded.bundle_list(&plain()).result.is_ok());
}

/// non_tty_format (plan D28): the configured format off a terminal, if set.
#[test]
fn test_the_preferred_format_is_the_configured_one_or_none() {
    let layers = ["schema_version: 9\nnon_tty_format: text\n"];
    assert_eq!(
        with(&[], &layers).library().preferred_format(&plain()),
        Some("text".to_string())
    );
    assert_eq!(
        with(&[], &[CONFIG]).library().preferred_format(&plain()),
        None
    );
    // A config the strict reader would refuse still yields its format: the
    // choice of a format must not fail the run that reports the failure.
    let bad = ["schema_version: 9\nnon_tty_format: json\nzzz: 1\n"];
    assert_eq!(
        with(&[], &bad).library().preferred_format(&plain()),
        Some("json".to_string())
    );
}

/// environment.md: with no project the home's configuration is read and its
/// content is not; a project with no bundles directory says so.
#[test]
fn test_listings_say_why_they_are_empty() {
    let demo: &[(&str, &str)] = &[ENVELOPE, ("fragments/a.md", "A\n")];
    let home = Setup {
        home_only: true,
        ..with(&[("demo", demo)], &[CONFIG])
    }
    .library();
    let list = ok(home.bundle_list(&plain()));
    assert!(
        list.rows.is_empty(),
        "the home's content is not a project's"
    );
    assert!(list.hint.starts_with("No project here: run 'ctxloom init'"));
    let bare = Setup {
        no_root: true,
        ..with(&[], &[CONFIG])
    }
    .library();
    // No bundles directory is no bundles (owner ruling 2026-11-17).
    let list = ok(bare.bundle_list(&plain()));
    assert!(list.rows.is_empty());
    assert!(list.hint.starts_with("Add remote bundles to a profile"));
    let rooted = ok(with(&[("demo", demo)], &[CONFIG])
        .library()
        .bundle_list(&plain()));
    assert_eq!(rooted.rows.len(), 1);
    let profiles = ok(home.profile_list(&plain()));
    assert!(profiles.hint.starts_with("No project here"));
    let profiles = ok(with(&[], &[CONFIG]).library().profile_list(&plain()));
    assert!(profiles.hint.starts_with("Use 'ctxloom profile create"));
    let items = ok(home.item_list(&plain(), ItemKind::Fragment, ""));
    assert!(items.hint.starts_with("No project here"));
    assert_eq!(items.kind, "fragment");
    let none = ok(bare.item_list(&plain(), ItemKind::Command, ""));
    assert_eq!(none.kind, "command");
    assert!(none.hint.starts_with("Add remote bundles"));
}

/// bundle.feature: showing a bundle with no bundles directory is refused.
#[test]
fn test_showing_a_bundle_with_no_bundles_directory_is_refused() {
    let bare = Setup {
        no_root: true,
        ..with(&[], &[CONFIG])
    }
    .library();
    assert!(matches!(
        bare.bundle_show(&plain(), "demo").result,
        Err(AppError::NoBundlesDir)
    ));
}

/// bundle.feature: show tells which fragments and commands have a distilled
/// form, and the first line of each, cut to 70 bytes.
#[test]
fn test_bundle_show_reports_distilled_forms_and_previews() {
    let long = "x".repeat(80);
    let long_fragment = format!("{long}\n");
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        ("fragments/plain.md", "\n\n  first line  \nsecond\n"),
        ("fragments/long.md", &long_fragment),
        ("fragments/both.md", "full\n"),
        ("fragments/both.distilled.md", "short\n"),
        ("prompts/p.md", "---\ndescription: d\n---\nPROMPT\n"),
        ("prompts/q.md", "Q\n"),
        ("prompts/q.distilled.md", "q\n"),
    ];
    let shown = ok(with(&[("b", files)], &[CONFIG])
        .library()
        .bundle_show(&plain(), "b"));
    assert_eq!(shown.fragments["plain"].preview, "first line");
    assert_eq!(
        shown.fragments["long"].preview,
        format!("{}\u{2026}", "x".repeat(67))
    );
    assert!(!shown.fragments["plain"].distilled);
    assert!(shown.fragments["both"].distilled);
    assert!(!shown.commands["p"].distilled);
    assert!(shown.commands["q"].distilled);
    assert_eq!(shown.commands["p"].preview, "PROMPT");
    assert_eq!(shown.commands["p"].description, "d");
}

/// bundle show's preview (Go's libraryPreview): the first non-blank line,
/// trimmed, cut at 70 bytes on a character boundary with an ellipsis.
#[test]
fn test_the_library_preview_cuts_at_seventy_bytes_on_a_character_boundary() {
    assert_eq!(library_preview(""), "");
    assert_eq!(library_preview("  \n  hello  \nworld"), "hello");
    let exact = "a".repeat(70);
    assert_eq!(library_preview(&exact), exact);
    let over = "a".repeat(71);
    assert_eq!(
        library_preview(&over),
        format!("{}\u{2026}", "a".repeat(67))
    );
    // 40 two-byte characters are 80 bytes; byte 67 is inside a character, so
    // the cut falls back to 66 (33 characters).
    let wide = "\u{e9}".repeat(40);
    assert_eq!(
        library_preview(&wide),
        format!("{}\u{2026}", "\u{e9}".repeat(33))
    );
    // 69 bytes of ASCII and a three-byte character end at 72: cut at 67.
    let edge = format!("{}\u{20ac}", "b".repeat(69));
    assert_eq!(
        library_preview(&edge),
        format!("{}\u{2026}", "b".repeat(67))
    );
}

/// bundle show: an unknown mcp server name falls back to the bundle's only
/// server; with several it is missing; a profile, skill and command show.
#[test]
fn test_viewing_one_item_of_each_kind() {
    let one: &[(&str, &str)] = &[ENVELOPE, ("mcp/only.yaml", "command: c\n")];
    let two: &[(&str, &str)] = &[
        ENVELOPE,
        ("mcp/a.yaml", "command: c\n"),
        ("mcp/b.yaml", "command: d\n"),
        ("prompts/p.md", "PROMPT-NO-NEWLINE"),
        // Fresh: it records its source's digest (T30).
        (
            "prompts/p.distilled.md",
            "---\nsource_sha256: dfe10d5714810a6292151055130f594559f8173c4ffa3ee8beee05361a4a2e37\n---\nshort\n",
        ),
        ("fragments/f.md", "plain\n"),
        ("profiles/pr.yaml", "description: d\nbundles: [two]\n"),
        ("skills/s/SKILL.md", "---\nname: s\n---\nbody\n"),
        ("skills/s/.meta.yaml", "tags: [t]\nnotes: nn\n"),
    ];
    let library = with(&[("one", one), ("two", two)], &[CONFIG]).library();
    let only = ok(library.bundle_view(&plain(), "one#mcp/anything", false));
    assert_eq!(viewed_mcp(&only), ("only", "c"));
    // An item's view is its data alone (step 10a U2): no content is drawn.
    assert_eq!(only.content, "");
    assert!(matches!(
        library
            .bundle_view(&plain(), "two#mcp/missing", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
    let named = ok(library.bundle_view(&plain(), "two#mcp/b", false));
    assert_eq!(viewed_mcp(&named), ("b", "d"));
    // The distilled form is only taken when asked for and there is one.
    let raw = ok(library.bundle_view(&plain(), "two#commands/p", false));
    assert_eq!(body(&raw), ("PROMPT-NO-NEWLINE".to_string(), false));
    let short = ok(library.bundle_view(&plain(), "two#commands/p", true));
    assert_eq!(body(&short), ("short\n".to_string(), true));
    let nodistilled = ok(library.bundle_view(&plain(), "two#fragments/f", true));
    assert_eq!(body(&nodistilled), ("plain\n".to_string(), false));
    let profile = ok(library.bundle_view(&plain(), "two#profiles/pr", false));
    let crate::Viewed::Profile(shown) = &profile.viewed else {
        panic!("a profile: {:?}", profile.viewed);
    };
    assert_eq!(
        (shown.description.as_str(), &shown.bundles[..]),
        ("d", &["two".to_string()][..])
    );
    assert!(matches!(
        library
            .bundle_view(&plain(), "two#profiles/none", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
    let skill = ok(library.bundle_view(&plain(), "two#skills/s", false));
    let crate::Viewed::Skill { name, skill } = &skill.viewed else {
        panic!("a skill: {:?}", skill.viewed);
    };
    assert_eq!((name.as_str(), skill.notes.as_str()), ("s", "nn"));
    assert_eq!(skill.tags, ["t"]);
    assert!(matches!(
        library
            .bundle_view(&plain(), "two#skills/none", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
    assert!(matches!(
        library
            .bundle_view(&plain(), "two#commands/none", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
    assert!(matches!(
        library
            .bundle_view(&plain(), "two#fragments/none", false)
            .result,
        Err(AppError::ViewMissing { .. })
    ));
}

/// fragment.feature / command.feature: a --bundle with nothing of the kind is
/// an empty listing; one nobody has is refused naming the bundles; a project
/// with no bundles at all lists nothing.
#[test]
fn test_listing_an_empty_kind_is_not_a_missing_bundle() {
    let bare: &[(&str, &str)] = &[ENVELOPE];
    let has: &[(&str, &str)] = &[ENVELOPE, ("prompts/p.md", "P\n")];
    let library = with(&[("bare", bare), ("has", has)], &[CONFIG]).library();
    assert!(
        ok(library.item_list(&plain(), ItemKind::Command, ""))
            .rows
            .len()
            == 1
    );
    assert!(ok(library.item_list(&plain(), ItemKind::Fragment, ""))
        .rows
        .is_empty());
    assert!(ok(library.item_list(&plain(), ItemKind::Command, "bare"))
        .rows
        .is_empty());
    assert!(library
        .item_list(&plain(), ItemKind::Command, "nobody")
        .result
        .is_err());
    let nothing = with(&[], &[CONFIG]).library();
    let list = ok(nothing.item_list(&plain(), ItemKind::Command, "anybody"));
    assert!(list.rows.is_empty());
}

/// fault_tolerance.feature: naming an item of the wrong kind says which
/// directory the reference named and which was wanted.
#[test]
fn test_a_reference_of_the_wrong_kind_names_both_directories() {
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        ("fragments/f.md", "F\n"),
        ("prompts/p.md", "P\n"),
        ("mcp/m.yaml", "command: c\n"),
    ];
    let library = with(&[("b", files)], &[CONFIG]).library();
    let kinds = |kind: ItemKind, reference: &str| match library
        .item_show(&plain(), kind, reference, false)
        .result
    {
        Err(AppError::WrongKind { got, want, .. }) => (got, want),
        other => panic!("{:?}", other.err()),
    };
    assert_eq!(
        kinds(ItemKind::Fragment, "b#commands/p"),
        ("commands".to_string(), "fragments".to_string())
    );
    assert_eq!(
        kinds(ItemKind::Command, "b#fragments/f"),
        ("fragments".to_string(), "commands".to_string())
    );
    assert_eq!(
        kinds(ItemKind::Fragment, "b#mcp/m"),
        ("mcp".to_string(), "fragments".to_string())
    );
}

/// skill.feature: a skill list narrows to a bundle; a skill's tags are its
/// bundle's then its own, each once.
#[test]
fn test_skills_list_by_bundle_and_merge_tags_without_repeats() {
    let skill = |name: &str| -> Vec<(String, String)> {
        vec![
            (
                format!("skills/{name}/SKILL.md"),
                format!("---\nname: {name}\ndescription: Does {name}\n---\nbody\n"),
            ),
            (
                format!("skills/{name}/.meta.yaml"),
                "tags: [shared, own]\n".to_string(),
            ),
        ]
    };
    let mut alpha: Vec<(String, String)> = skill("one");
    alpha.push((
        "bundle.yaml".to_string(),
        "schema_version: 4\nversion: 1.0.0\ntags: [shared, top]\n".to_string(),
    ));
    let alpha_refs: Vec<(&str, &str)> = alpha
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let beta_files = skill("two");
    let mut beta_refs: Vec<(&str, &str)> = beta_files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    beta_refs.push(ENVELOPE);
    let library = with(&[("alpha", &alpha_refs), ("beta", &beta_refs)], &[CONFIG]).library();
    let all = ok(library.skill_list(&plain(), ""));
    assert_eq!(all.total, 2);
    assert_eq!(all.rows.len(), 2);
    let only = ok(library.skill_list(&plain(), "beta"));
    assert_eq!(only.total, 2);
    assert_eq!(only.rows.len(), 1);
    assert_eq!(only.rows[0].source, "beta");
    assert_eq!(only.rows[0].name, "beta/two");
    let first = all.rows.iter().find(|r| r.source == "alpha").unwrap();
    assert_eq!(first.tags, ["shared", "top", "own"]);
    assert_eq!(first.description, "Does one");
}

const AGENT_DEV: &str = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\ndefault_agent: dev\n";

/// profile.feature: a profile of the project bundle is named bare, any other
/// bundle's by its full reference, and its display name is the bare one.
#[test]
fn test_profiles_of_other_bundles_are_named_by_their_full_reference() {
    let project: &[(&str, &str)] = &[ENVELOPE, ("profiles/mine.yaml", "description: m\n")];
    let other: &[(&str, &str)] = &[ENVELOPE, ("profiles/theirs.yaml", "description: t\n")];
    let library = with(&[("project", project), ("other", other)], &[CONFIG]).library();
    let rows = ok(library.profile_list(&plain())).rows;
    let named: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.display_name.as_str(), r.bundle.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            (
                "ctxloom+local:other#profiles/theirs",
                "theirs",
                "ctxloom+local:other"
            ),
            ("mine", "mine", "ctxloom+local:project"),
        ]
    );
    let shown = ok(library.profile_show(&plain(), "ctxloom+local:other#profiles/theirs"));
    assert_eq!(shown.name, "ctxloom+local:other#profiles/theirs");
    assert_eq!(shown.bundle, "ctxloom+local:other");
}

/// A hook of a profile that does not read as a hook is left out of what
/// `profile show` gives and is SAID, with where it stands and why: it is never
/// dropped silently.
#[test]
fn test_profile_show_says_a_hook_it_leaves_out() {
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "profiles/hooked.yaml",
            "hooks:\n  unified:\n    pre_tool:\n      - command: ok\n      - command: bad\n        tool: nope\n",
        ),
    ];
    let library = with(&[("project", project)], &[CONFIG]).library();
    let out = library.profile_show(&plain(), "hooked");
    let said: Vec<(&str, &str)> = out
        .notices
        .iter()
        .filter_map(|n| match n {
            Notice::ProfileHookUnread { profile, at, .. } => Some((profile.as_str(), at.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(said, [("hooked", "hooks.unified.pre_tool[1]")]);
    let shown = ok(out);
    assert_eq!(shown.hooks.unified["pre_tool"].len(), 1);
}

/// profile.go: a parent that does not exist is skipped with a finding that
/// says whether it is missing here or not installed, and suggests the one
/// other bundle that has a profile of that name.
#[test]
fn test_a_missing_parent_is_said_with_the_right_remedy() {
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        ("profiles/local.yaml", "parents: [ghost]\n"),
        (
            "profiles/remote.yaml",
            "parents: [\"https://example.com/r.git#profiles/x\"]\n",
        ),
    ];
    let other: &[(&str, &str)] = &[ENVELOPE, ("profiles/ghost.yaml", "description: g\n")];
    let library = with(&[("project", project), ("other", other)], &[CONFIG]).library();
    let run = |profile: &str| {
        let request = client_args::RunRequest {
            profile: profile.to_string(),
            ..client_args::RunRequest::default()
        };
        ok(library.dry_run(&plain(), &request)).plan.findings
    };
    let local = run("local");
    assert_eq!(local.len(), 1);
    assert!(
        local[0].text.contains("parent ghost does not exist"),
        "{}",
        local[0].text
    );
    assert!(
        local[0]
            .remedy
            .starts_with("did you mean ctxloom+local:other#profiles/ghost?"),
        "{}",
        local[0].remedy
    );
    let remote = run("remote");
    assert_eq!(remote.len(), 1);
    assert!(
        remote[0].text.contains("not installed"),
        "{}",
        remote[0].text
    );
    assert_eq!(remote[0].remedy, "ctxloom deps pull");
}

fn search_bundle() -> Vec<(String, String)> {
    let mut files = vec![
        (
            "bundle.yaml".to_string(),
            "schema_version: 4\nversion: 1.0.0\n".to_string(),
        ),
        (
            "fragments/alpha.md".to_string(),
            "---\ntags: [zebra]\n---\nA\n".to_string(),
        ),
        ("fragments/zebra-fragment.md".to_string(), "Z\n".to_string()),
        (
            "fragments/plain.md".to_string(),
            "---\ntags: [other]\n---\nP\n".to_string(),
        ),
        ("prompts/zebra-prompt.md".to_string(), "C\n".to_string()),
        ("prompts/unrelated.md".to_string(), "C\n".to_string()),
        (
            "profiles/zebra-profile.yaml".to_string(),
            "description: d\n".to_string(),
        ),
        (
            "profiles/by-description.yaml".to_string(),
            "description: a zebra herd\n".to_string(),
        ),
        (
            "profiles/by-tag.yaml".to_string(),
            "tags: [zebra]\n".to_string(),
        ),
        (
            "profiles/nothing.yaml".to_string(),
            "description: d\ntags: [x]\n".to_string(),
        ),
        (
            "skills/zebra-skill/SKILL.md".to_string(),
            "---\nname: zebra-skill\ndescription: d\n---\nb\n".to_string(),
        ),
        (
            "skills/by-desc/SKILL.md".to_string(),
            "---\nname: by-desc\ndescription: about a zebra\n---\nb\n".to_string(),
        ),
        (
            "skills/by-tag/SKILL.md".to_string(),
            "---\nname: by-tag\ndescription: d\n---\nb\n".to_string(),
        ),
        (
            "skills/by-tag/.meta.yaml".to_string(),
            "tags: [zebra]\n".to_string(),
        ),
        (
            "skills/other/SKILL.md".to_string(),
            "---\nname: other\ndescription: d\n---\nb\n".to_string(),
        ),
        (
            "mcp/zebra-server.yaml".to_string(),
            "command: run-zebra\n".to_string(),
        ),
        (
            "mcp/by-command.yaml".to_string(),
            "command: zebra-bin --x\n".to_string(),
        ),
        (
            "mcp/by-url.yaml".to_string(),
            "url: https://zebra.example/mcp\n".to_string(),
        ),
        (
            "mcp/by-endpoint.yaml".to_string(),
            "served_by: session-endpoint\n".to_string(),
        ),
        ("mcp/quiet.yaml".to_string(), "command: quiet\n".to_string()),
    ];
    files.sort();
    files
}

fn search_library() -> crate::Library {
    let files = search_bundle();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let layers = ["schema_version: 9\nagents:\n  d:\n    engine: claude-code\n    profiles: [all]\ndefault_agent: d\n"];
    let mut with_all = refs.clone();
    with_all.push(("profiles/all.yaml", "bundles: [project]\n"));
    Setup {
        bundles: &[("project", &with_all)],
        layers: &layers,
        ..Setup::default()
    }
    .library()
}

fn ask(query: &str, kind: &str) -> SearchRequest {
    SearchRequest {
        query: query.to_string(),
        kind: kind.to_string(),
        local: true,
        ..SearchRequest::default()
    }
}

fn hits(result: &crate::SearchResults) -> Vec<(String, String, String)> {
    result
        .local
        .iter()
        .map(|h| (h.kind.clone(), h.name.clone(), h.r#match.clone()))
        .collect()
}

fn pick(kind: &str, name: &str, how: &str) -> (String, String, String) {
    (kind.to_string(), name.to_string(), how.to_string())
}

/// search.feature: every kind is searched, a match is by name, then (kind
/// by kind) description or tag; nothing else is a hit.
#[test]
fn test_a_search_finds_each_kind_by_the_fields_that_kind_has() {
    let library = search_library();
    let all = ok(library.search(&plain(), &ask("zebra", "")));
    assert_eq!(all.count as usize, all.local.len());
    assert_eq!(all.hidden_local, 0);
    assert_eq!(
        hits(&all),
        [
            pick("mcp_server", "by-command", "name"),
            pick("mcp_server", "by-url", "name"),
            pick("skill", "project/zebra-skill", "name"),
            pick("fragment", "zebra-fragment", "name"),
            pick("profile", "zebra-profile", "name"),
            pick("command", "zebra-prompt", "name"),
            pick("mcp_server", "zebra-server", "name"),
            pick("fragment", "alpha", "tag"),
            pick("profile", "by-tag", "tag"),
            pick("skill", "project/by-tag", "tag"),
            pick("profile", "by-description", "description"),
            pick("skill", "project/by-desc", "description"),
        ]
    );
    let none = ok(library.search(&plain(), &ask("qqq", "")));
    assert!(none.local.is_empty());
}

/// `--kind` narrows a search to that one kind.
#[test]
fn test_a_search_by_type_looks_at_that_kind_only() {
    let library = search_library();
    let names = |kind: &str| -> Vec<String> {
        ok(library.search(&plain(), &ask("zebra", kind)))
            .local
            .iter()
            .map(|h| format!("{}:{}", h.kind, h.name))
            .collect()
    };
    assert_eq!(names("command"), ["command:zebra-prompt"]);
    assert_eq!(
        names("fragment"),
        ["fragment:zebra-fragment", "fragment:alpha"]
    );
    assert_eq!(
        names("skill"),
        [
            "skill:project/zebra-skill",
            "skill:project/by-tag",
            "skill:project/by-desc"
        ]
    );
    assert_eq!(
        names("profile"),
        [
            "profile:zebra-profile",
            "profile:by-tag",
            "profile:by-description"
        ]
    );
    assert_eq!(
        names("mcp_server"),
        [
            "mcp_server:by-command",
            "mcp_server:by-url",
            "mcp_server:zebra-server"
        ]
    );
    assert!(names("bundle").is_empty());
}

/// search.feature: the registered servers are matched on name or on what
/// they run, reach or are served by.
#[test]
fn test_a_server_is_found_by_its_name_or_its_target() {
    let library = search_library();
    let found = ok(library.search(&plain(), &ask("session-endpoint", "mcp_server")));
    assert_eq!(found.local.len(), 1);
    assert_eq!(found.local[0].name, "by-endpoint");
    assert_eq!(found.local[0].source, "session-endpoint");
    let by_url = ok(library.search(&plain(), &ask("example/mcp", "mcp_server")));
    assert_eq!(by_url.local[0].source, "https://zebra.example/mcp");
    let by_command = ok(library.search(&plain(), &ask("quiet", "mcp_server")));
    assert_eq!(by_command.local[0].source, "quiet");
    let by_name = ok(library.search(&plain(), &ask("by-command", "mcp_server")));
    assert_eq!(by_name.local[0].source, "zebra-bin --x");
}

/// search.feature: --tag with no query lists the fragments with that tag and
/// nothing of the other kinds.
#[test]
fn test_a_search_by_tag_alone_lists_fragments_only() {
    let library = search_library();
    let request = SearchRequest {
        tags: vec!["zebra".to_string()],
        local: true,
        ..SearchRequest::default()
    };
    let found = ok(library.search(&plain(), &request));
    assert_eq!(hits(&found), [pick("fragment", "alpha", "name")]);
}

/// search.feature: --remote alone is refused; with --local it is a local
/// search; neither is a local search.
#[test]
fn test_remote_search_is_refused_unless_local_is_asked_too() {
    let library = search_library();
    let both = SearchRequest {
        query: "zebra".to_string(),
        local: true,
        remote: true,
        ..SearchRequest::default()
    };
    assert!(!ok(library.search(&plain(), &both)).local.is_empty());
    let neither = SearchRequest {
        query: "zebra".to_string(),
        ..SearchRequest::default()
    };
    assert!(!ok(library.search(&plain(), &neither)).local.is_empty());
}

/// search.feature: at most 100 local results; the rest are counted and a
/// warning says to narrow.
#[test]
fn test_a_search_caps_its_local_results_and_says_so() {
    let mut files: Vec<(String, String)> = (0..105)
        .map(|i| (format!("fragments/hit{i:03}.md"), "x\n".to_string()))
        .collect();
    files.push((ENVELOPE.0.to_string(), ENVELOPE.1.to_string()));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let library = with(&[("b", &refs)], &[CONFIG]).library();
    let out = library.search(&plain(), &ask("hit", "fragment"));
    assert_eq!(out.notices.len(), 1);
    assert!(matches!(
        &out.notices[0],
        Notice::LocalMatchesHidden { hidden: 5, .. }
    ));
    let found = out.result.unwrap();
    assert_eq!(
        (found.count, found.hidden_local, found.local.len()),
        (100, 5, 100)
    );
    // Exactly the cap is not over it.
    let exact = library.search(&plain(), &ask("hit00", "fragment"));
    assert!(exact.notices.is_empty());
    let found = exact.result.unwrap();
    assert_eq!((found.count, found.hidden_local), (10, 0));
    let full: Vec<(String, String)> = (0..100)
        .map(|i| (format!("fragments/hit{i:03}.md"), "x\n".to_string()))
        .chain([(ENVELOPE.0.to_string(), ENVELOPE.1.to_string())])
        .collect();
    let refs: Vec<(&str, &str)> = full.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let out = with(&[("b", &refs)], &[CONFIG])
        .library()
        .search(&plain(), &ask("hit", "fragment"));
    assert!(out.notices.is_empty());
    assert_eq!(out.result.unwrap().hidden_local, 0);
}

fn say(d: &dyn coded_diagnostic::Diagnostic) -> String {
    d.code().to_string()
}

type Files = Vec<(&'static str, &'static str)>;

fn two_servers() -> (Files, Files) {
    (
        vec![ENVELOPE, ("mcp/srv.yaml", "command: one\n")],
        vec![ENVELOPE, ("mcp/srv.yaml", "command: two\n")],
    )
}

/// mcp.feature: a server name two bundles declare is withheld from the
/// second with a fatal finding; one bundle reached twice is not a clash.
#[test]
fn test_a_server_name_claimed_by_two_bundles_is_a_finding_but_one_bundle_twice_is_not() {
    let (x, y) = two_servers();
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        ("profiles/clash.yaml", "bundles: [x, y]\n"),
        ("profiles/twice-a.yaml", "bundles: [x]\n"),
        ("profiles/twice-b.yaml", "bundles: [x]\n"),
    ];
    let layers = ["schema_version: 9\nagents:\n  twice:\n    engine: claude-code\n    profiles: [twice-a, twice-b]\n"];
    let library = with(&[("project", project), ("x", &x), ("y", &y)], &layers).library();
    let clash = client_args::RunRequest {
        profile: "clash".to_string(),
        ..client_args::RunRequest::default()
    };
    let plan = ok(library.dry_run(&plain(), &clash)).plan;
    assert_eq!(plan.findings.len(), 1);
    assert!(plan.findings[0]
        .text
        .starts_with("MCP server name \"srv\" is claimed by two different sources"));
    assert!(plan.findings[0].fatal);
    let twice = client_args::RunRequest {
        agent: "twice".to_string(),
        ..client_args::RunRequest::default()
    };
    assert!(ok(library.dry_run(&plain(), &twice))
        .plan
        .findings
        .is_empty());
}

/// owner rulings 40-44: an agent's engine is the one it names, else claude-code;
/// its model and effort are its own, and its permissions the engine's default
/// document unless its block writes one (rulings 135, 137: taken whole).
#[test]
fn test_an_agent_resolves_its_engine_model_and_permissions() {
    let project: &[(&str, &str)] = &[ENVELOPE, ("profiles/plain.yaml", "description: p\n")];
    let layers = ["schema_version: 9\nagents:\n  bare:\n    engine: opencode\n  silent:\n    profiles: [plain]\n  typed:\n    engine: mock\n    engines:\n      mock:\n        model: m1\n        effort: low\n  planner:\n    engine: claude-code\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: plan\n"];
    let library = with(&[("project", project)], &layers).library();
    let resolved = |name: &str| {
        ok(library.agent_show(&plain(), name, &say))
            .resolved
            .unwrap_or_else(|| panic!("{name} did not resolve"))
    };
    assert_eq!(resolved("bare").engine, "opencode");
    assert_eq!(resolved("bare").command, "opencode");
    assert_eq!(resolved("bare").settings.permissions.value, None);
    assert_eq!(resolved("silent").engine, "claude-code");
    assert_eq!(
        resolved("silent").settings.permissions.value,
        Some(serde_json::json!({"defaultMode": "acceptEdits"}))
    );
    assert_eq!(resolved("silent").settings.permissions.source, "default");
    let typed = resolved("typed");
    assert_eq!(
        (
            typed.engine.as_str(),
            typed.settings.model.value.as_deref().unwrap_or(""),
            typed.settings.effort.value.as_deref().unwrap_or(""),
        ),
        ("mock", "m1", "low")
    );
    assert_eq!(typed.settings.permissions.value, None);
    let planner = resolved("planner").settings.permissions;
    assert_eq!(
        planner.value,
        Some(serde_json::json!({"defaultMode": "plan"}))
    );
    assert_eq!(planner.source, "/p/.ctxloom/layer-0.yaml");
    assert_eq!(planner.line, "{defaultMode: plan}");
}

/// agent.feature: a bundle's server that is reached by URL or served by the
/// session needs nothing on PATH; one that is run needs its command, unless
/// the container image stages it.
#[test]
fn test_requirements_name_only_the_commands_a_host_must_have() {
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        ("mcp/run.yaml", "command: tool --flag\n"),
        ("mcp/staged.yaml", "command: ltk serve\n"),
        (
            "mcp/remote.yaml",
            "url: https://x.example/mcp\ncommand: ignored\n",
        ),
        (
            "mcp/endpoint.yaml",
            "served_by: session-endpoint\ncommand: ignored2\n",
        ),
        ("mcp/blank.yaml", "args: [a]\n"),
        ("profiles/all.yaml", "bundles: [project]\n"),
    ];
    let layers =
        ["schema_version: 9\nagents:\n  a:\n    engine: claude-code\n    profiles: [all]\n"];
    let shown = ok(with(&[("project", files)], &layers)
        .library()
        .agent_show(&plain(), "a", &say));
    let commands: Vec<(&str, &str)> = shown
        .requirements
        .iter()
        .map(|r| (r.command.as_str(), r.sources[0].reference.as_str()))
        .collect();
    assert_eq!(commands, [("tool", "run")]);
    assert!(shown.requirements_error.is_empty());
}

/// A profile's fragment reference (`<bundle>#fragments/<f>`) names one
/// fragment, no bundle: it asks nothing of the host for its bundle's
/// `requires.commands` or servers, and is no requirements error (Go's
/// `RequiredCommandsForResolved` read it as a bundle and failed, the defect
/// its `reportBundleRefLoadFailure` already set aside for servers and hooks).
#[test]
fn test_a_fragment_reference_requires_nothing_of_its_bundle() {
    let tools: &[(&str, &str)] = &[
        (
            "bundle.yaml",
            "schema_version: 4\nversion: 1.0.0\nrequires:\n  commands: [git]\n",
        ),
        ("fragments/f.md", "F-BODY"),
        ("mcp/run.yaml", "command: tool --flag\n"),
    ];
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        ("profiles/one.yaml", "bundles: [\"tools#fragments/f\"]\n"),
    ];
    let layers =
        ["schema_version: 9\nagents:\n  a:\n    engine: claude-code\n    profiles: [one]\n"];
    let shown = ok(with(&[("tools", tools), ("project", project)], &layers)
        .library()
        .agent_show(&plain(), "a", &say));
    assert!(
        shown.requirements_error.is_empty(),
        "{}",
        shown.requirements_error
    );
    assert!(shown.requirements.is_empty(), "{:?}", shown.requirements);
    assert!(shown.resolved.is_some(), "{}", shown.resolution_error);
}

/// Owner rulings 135, 137: the permissions an agent runs with are its block's
/// for the engine it runs on, whole, else that engine's default document; a
/// block for another engine says nothing of this one.
#[test]
fn test_the_permissions_follow_the_block_of_the_engine_run_on_then_the_default() {
    let project: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let layers = ["schema_version: 9\nagents:\n  foreign:\n    engine: claude-code\n    engines:\n      opencode:\n        permissions:\n          edit: deny\n  own:\n    engine: claude-code\n    engines:\n      claude-code:\n        permissions:\n          mode: plan\n  modeless:\n    engine: claude-code\n    engines:\n      claude-code:\n        permissions:\n          other: x\n  mocked:\n    engine: mock\n"];
    let library = with(&[("project", project)], &layers).library();
    let seen = |name: &str| {
        ok(library.agent_show(&plain(), name, &say))
            .resolved
            .unwrap()
            .settings
            .permissions
            .value
    };
    let default = Some(serde_json::json!({"defaultMode": "acceptEdits"}));
    assert_eq!(seen("foreign"), default);
    assert_eq!(seen("own"), Some(serde_json::json!({"mode": "plan"})));
    assert_eq!(seen("modeless"), Some(serde_json::json!({"other": "x"})));
    assert_eq!(seen("mocked"), None);
}

/// run.feature: workspace and runtime are the flag's or the binding's, else
/// the project's, else none and the host.
#[test]
fn test_a_dry_run_settles_the_workspace_and_runtime_axes() {
    let agent = "agents:\n  dev:\n    engine: claude-code\n    runtime: container-rootless\n  plain:\n    engine: claude-code\n";
    let run = |layers: &str, request: client_args::RunRequest| {
        let layers = [layers];
        ok(with(&[], &layers).library().dry_run(&plain(), &request))
            .plan
            .axes
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let dev = client_args::RunRequest {
        agent: "dev".to_string(),
        ..client_args::RunRequest::default()
    };
    let plain_agent = client_args::RunRequest {
        agent: "plain".to_string(),
        ..client_args::RunRequest::default()
    };
    let bare = format!("schema_version: 9\n{agent}");
    assert_eq!(run(&bare, dev.clone()), pair("none", "container-rootless"));
    assert_eq!(run(&bare, plain_agent.clone()), pair("none", "host"));
    let configured =
        format!("schema_version: 9\nworkspace: worktree\nruntime: container-rootful\n{agent}");
    assert_eq!(
        run(&configured, dev.clone()),
        pair("worktree", "container-rootless")
    );
    assert_eq!(
        run(&configured, plain_agent.clone()),
        pair("worktree", "container-rootful")
    );
    let flagged = client_args::RunRequest {
        workspace: "none".to_string(),
        ..plain_agent
    };
    assert_eq!(run(&configured, flagged), pair("none", "container-rootful"));
}

/// run.feature: the prompt is the one given, else the saved command's body.
#[test]
fn test_the_prompt_is_given_or_the_saved_commands_body() {
    let files: &[(&str, &str)] = &[ENVELOPE, ("prompts/saved.md", "SAVED BODY\n")];
    let layers = ["schema_version: 9\nagents:\n  d:\n    engine: claude-code\ndefault_agent: d\n"];
    let library = with(&[("b", files)], &layers).library();
    let prompt = |given: &str, saved: &str| {
        library
            .dry_run(
                &plain(),
                &client_args::RunRequest {
                    prompt: given.to_string(),
                    saved_command: saved.to_string(),
                    ..client_args::RunRequest::default()
                },
            )
            .result
            .map(|p| p.plan.prompt)
    };
    assert_eq!(prompt("", "").unwrap(), "");
    assert_eq!(prompt("given", "").unwrap(), "given");
    assert_eq!(prompt("given", "saved").unwrap(), "given");
    assert_eq!(prompt("", "saved").unwrap(), "SAVED BODY\n");
    assert!(matches!(
        prompt("", "nosuch"),
        Err(AppError::SavedCommand { .. })
    ));
}

/// fault_tolerance.feature: with --degraded the default agent may be missing
/// and the run goes on with nothing; any other missing agent is still named.
#[test]
fn test_degraded_tolerates_a_missing_default_agent_only() {
    let degraded = client_args::Flags {
        degraded: true,
        ..plain()
    };
    let nothing = with(&[], &[CONFIG]).library();
    let plan = ok(nothing.dry_run(&degraded, &client_args::RunRequest::default())).plan;
    assert!(plan.profiles.is_empty());
    assert!(matches!(
        nothing
            .dry_run(&plain(), &client_args::RunRequest::default())
            .result,
        Err(AppError::LaunchNoAgents)
    ));
    let named = client_args::RunRequest {
        agent: "nosuch".to_string(),
        ..client_args::RunRequest::default()
    };
    assert!(matches!(
        nothing.dry_run(&degraded, &named).result,
        Err(AppError::LaunchNoAgent { .. })
    ));
    let ghost = with(&[], &["schema_version: 9\ndefault_agent: ghost\n"]).library();
    assert!(ghost
        .dry_run(&degraded, &client_args::RunRequest::default())
        .result
        .is_ok());
    assert!(matches!(
        ghost
            .dry_run(&plain(), &client_args::RunRequest::default())
            .result,
        Err(AppError::LaunchNoAgent { .. })
    ));
}

/// run.feature: warnings (a placeholder left as written) are said but are not
/// the startup gate's findings.
#[test]
fn test_only_failing_findings_are_the_plans_findings() {
    let files: &[(&str, &str)] = &[ENVELOPE, ("fragments/f.md", "hello {{unset}}\n")];
    let library = with(&[("b", files)], &[CONFIG]).library();
    let request = client_args::RunRequest {
        fragments: vec!["f".to_string()],
        ..client_args::RunRequest::default()
    };
    let out = library.dry_run(&plain(), &request);
    assert_eq!(out.notices.len(), 1, "the warning is said");
    let previewed = out.result.unwrap();
    assert!(previewed.plan.findings.is_empty());
    assert!(previewed.fatal.is_empty());
}

/// operations.AssembleContext: with no ask the default agent's profiles are
/// assembled; with an ask of any kind they are not.
#[test]
fn test_assembling_with_no_ask_takes_the_default_agents_profiles() {
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        ("profiles/dev.yaml", "bundles: [demo]\n"),
        ("fragments/own.md", "---\ntags: [t]\n---\nOWN\n"),
    ];
    let demo: &[(&str, &str)] = &[ENVELOPE, ("fragments/testing.md", "TEST-BODY\n")];
    let library = with(&[("project", project), ("demo", demo)], &[AGENT_DEV]).library();
    let by_default = ok(library.assemble(&plain(), &crate::AssembleRequest::default()));
    assert_eq!(by_default.profiles, ["dev"]);
    assert!(by_default.context.contains("TEST-BODY"));
    for request in [
        crate::AssembleRequest {
            fragments: vec!["own".to_string()],
            ..crate::AssembleRequest::default()
        },
        crate::AssembleRequest {
            tags: vec!["t".to_string()],
            ..crate::AssembleRequest::default()
        },
    ] {
        let asked = ok(library.assemble(&plain(), &request));
        assert!(asked.profiles.is_empty(), "{:?}", asked.profiles);
        assert!(!asked.context.contains("TEST-BODY"));
    }
    let named = ok(library.assemble(
        &plain(),
        &crate::AssembleRequest {
            profiles: vec!["dev".to_string()],
            ..crate::AssembleRequest::default()
        },
    ));
    assert_eq!(named.profiles, ["dev"]);
}

fn degraded() -> client_args::Flags {
    client_args::Flags {
        degraded: true,
        ..plain()
    }
}

/// fault_tolerance.feature: a value of the wrong shape in any layer makes the
/// config unreadable (the defaults alone), even when a later layer mends it.
#[test]
fn test_a_layer_of_the_wrong_shape_reduces_the_config_even_if_a_later_layer_mends_it() {
    let layers = [
        "schema_version: 9\ncompanions: acme\n",
        "schema_version: 9\ncompanions:\n  beta: {}\neditor:\n  command: vim\n",
    ];
    let library = with(&[], &layers).library();
    let editor = ok(library.config_show(&degraded(), Some("editor"), false));
    assert_eq!(editor.json, serde_json::json!({}));
    let companions = ok(library.config_show(&degraded(), Some("companions"), false));
    assert_eq!(companions.json, serde_json::json!([]));
    // Mended on its own, the later layer reads.
    let mended = with(&[], &layers[1..]).library();
    let editor = ok(mended.config_show(&plain(), Some("editor"), false));
    assert_eq!(editor.json["command"]["value"], "vim");
}

/// fault_tolerance.feature: each violation is said as a warning with what to
/// do about it: remove an unknown key, or give a known one a value it accepts.
#[test]
fn test_a_violation_is_said_with_its_remedy() {
    let layers = ["schema_version: 9\nzzz: 1\ncompanions: acme\n"];
    let out = with(&[], &layers)
        .library()
        .config_show(&degraded(), None, false);
    let remedies: Vec<&str> = out
        .notices
        .iter()
        .filter_map(|n| match n {
            Notice::Finding { remedy, .. } => Some(remedy.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        remedies,
        [
            "remove or rename the key in config.yaml (ctxloom config edit)",
            "give the key a value the schema accepts, or remove it (ctxloom config edit)",
        ]
    );
}

/// fault_tolerance.feature: --degraded drops an unknown key, at the top and
/// below a section, and reads on.
#[test]
fn test_degraded_drops_unknown_keys_at_any_depth() {
    let layers = ["schema_version: 9\nzzz: 1\neditor:\n  command: vim\n  nonsense: 2\n"];
    let library = with(&[], &layers).library();
    let shown = ok(library.config_show(&degraded(), None, true));
    assert!(shown.json.get("zzz").is_none(), "{}", shown.json);
    assert_eq!(shown.json["editor"]["command"]["value"], "vim");
    assert_eq!(shown.json["editor"].as_object().map(|o| o.len()), Some(1));
}

/// merge.go dropEnginelessAgents: an agent bound by profiles alone is kept,
/// one with an empty list of profiles and no engine is dropped.
#[test]
fn test_an_agent_is_kept_when_profiles_alone_bind_it() {
    let layers = ["schema_version: 9\nagents:\n  by-profiles:\n    profiles: [p]\n  empty:\n    profiles: []\n    runtime: host\n"];
    let out = with(&[], &layers).library().agent_list(&plain());
    assert_eq!(out.notices.len(), 1);
    let rows = out.result.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["by-profiles"]
    );
}

/// The sections `config show` accepts come from the schema and include the well-known ones such as `editor` and `companions`.
#[test]
fn test_the_config_sections_are_the_schemas() {
    let sections = crate::Library::config_sections();
    assert!(sections.contains(&"editor") && sections.contains(&"companions"));
    assert!(sections.len() > 10);
    assert!(sections.iter().all(|s| !s.is_empty() && *s != "xyzzy"));
}

/// A live probe (2026-11-09): the model never reached the engine. The plan
/// names the agent's model and effort; an agent with none names none, and the
/// engine block never supplies them (owner ruling 40).
#[test]
fn test_a_dry_run_carries_the_agent_s_model_and_effort() {
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: haiku\n        effort: low\n  bare:\n    engine: claude-code\n"];
    let library = with(&[], &layers).library();
    let plan = |agent: &str| {
        ok(library.dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        ))
        .plan
    };
    let dev = plan("dev");
    assert_eq!(
        (dev.engine.as_str(), dev.model.as_str(), dev.effort.as_str()),
        ("claude-code", "haiku", "low")
    );
    let bare = plan("bare");
    assert_eq!((bare.model.as_str(), bare.effort.as_str()), ("", ""));
}

/// Owner rulings 135, 137: the plan carries the agent's permissions document
/// for the run's engine as JSON text in the order it was written (its block's,
/// else the engine's default: claude's `{defaultMode: acceptEdits}`, opencode's
/// none); a launch with no agent carries none.
#[test]
fn test_a_dry_run_carries_the_agent_s_permissions_document_in_its_order() {
    let layers = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    engines:\n      claude-code:\n        permissions:\n          mode: plan\n          deny: [WebFetch]\n          allow: [Read]\n  bare:\n    engine: claude-code\n  oc:\n    engine: opencode\n  ocw:\n    engine: opencode\n    engines:\n      opencode:\n        permissions:\n          z: deny\n          \"*\": ask\n"];
    let library = with(&[], &layers).library();
    let plan = |agent: &str| {
        ok(library.dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        ))
        .plan
        .permissions
    };
    assert_eq!(
        plan("dev").as_deref(),
        Some(r#"{"mode":"plan","deny":["WebFetch"],"allow":["Read"]}"#)
    );
    assert_eq!(
        plan("bare").as_deref(),
        Some(r#"{"defaultMode":"acceptEdits"}"#)
    );
    assert_eq!(plan("oc"), None);
    assert_eq!(plan("ocw").as_deref(), Some(r#"{"z":"deny","*":"ask"}"#));
}

/// Ruling 57 (amends 54): `run --engine X` plans the agent on X: its block for
/// X (model, effort), else X's defaults (no flag); its runtime and env are
/// kept; X's engine block drives it.
/// Owner ruling 135 (replacing ruling 125's check): a dry run refuses no
/// word of an engine's document; claude's and opencode's blocks are passed on
/// as written, whatever they say.
#[test]
fn test_a_dry_run_checks_nothing_in_an_engine_s_permissions_document() {
    let plan = |mode: &str, engine: &str| {
        let layers = [format!(
            "schema_version: 9\nagents:\n  dev:\n    engine: {engine}\n    engines:\n      {engine}:\n        permissions:\n          mode: {mode}\n"
        )];
        let layers: Vec<&str> = layers.iter().map(String::as_str).collect();
        with(&[], &layers).library().dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: "dev".to_string(),
                ..client_args::RunRequest::default()
            },
        )
    };
    for (mode, engine) in [
        ("auto", "claude-code"),
        ("DontAsk", "claude-code"),
        ("manual", "claude-code"),
        ("anything", "opencode"),
    ] {
        assert_eq!(
            ok(plan(mode, engine)).plan.permissions,
            Some(format!(r#"{{"mode":"{mode}"}}"#)),
            "{mode} on {engine}"
        );
    }
}

/// A dry run with `--engine` reads the agent's settings block for that engine, so the plan follows the engine actually run and not the agent's declared one.
#[test]
fn test_a_dry_run_on_another_engine_takes_the_agent_s_block_for_it() {
    let layers = ["schema_version: 9\nengines:\n  opencode:\n    auth: none\nagents:\n  dev:\n    engine: claude-code\n    runtime: container-rootless\n    env: [ALPHA]\n    engines:\n      claude-code:\n        model: haiku\n        effort: low\n      opencode:\n        model: opencode/big-pickle\n  lone:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: haiku\n"];
    let library = with(&[], &layers).library();
    let plan = |agent: &str, engine: &str| {
        ok(library.dry_run(
            &trusted(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                engine: engine.to_string(),
                // no agent: a selection by hand
                profile: if agent.is_empty() {
                    "p".to_string()
                } else {
                    String::new()
                },
                ..client_args::RunRequest::default()
            },
        ))
        .plan
    };
    let other = plan("dev", "opencode");
    assert_eq!(
        (
            other.engine.as_str(),
            other.model.as_str(),
            other.effort.as_str()
        ),
        ("opencode", "opencode/big-pickle", "")
    );
    assert_eq!(other.axes.1, "container-rootless", "the runtime is kept");
    assert_eq!(other.drive.command, "opencode");
    assert_eq!(
        other.drive.auth.value,
        library::config::engines::AuthSource::None,
        "the engine's own block drives it"
    );
    assert_eq!(
        vars(&other.drive.env),
        ["TASKLOOM_HOME", "ALPHA"],
        "the agent's env is kept, over the defaults"
    );
    // the dry run reports each value with the layer that said it
    let settings = other.settings.expect("an agent's run reports its settings");
    assert_eq!(
        (
            settings.model.value.as_deref(),
            settings.model.source.as_str()
        ),
        (Some("opencode/big-pickle"), "/p/.ctxloom/layer-0.yaml")
    );
    assert_eq!(
        (settings.effort.value, settings.effort.source.as_str()),
        (None, "default")
    );
    assert_eq!(settings.runtime.value, "container-rootless");
    // no block for the engine: its defaults, no flag
    let lone = plan("lone", "opencode");
    assert_eq!((lone.model.as_str(), lone.effort.as_str()), ("", ""));
    assert_eq!(lone.settings.unwrap().model.source, "default");
}

/// owner ruling 46, step 10a U7: the program an engine runs comes from the
/// home layer until the user trusts the project; an untrusted project's own
/// config cannot name it (nor a credentials file), and is told so. Model,
/// effort, permissions and a non-host runtime stay the project's.
#[test]
fn test_an_untrusted_project_config_cannot_set_the_engine_command_and_is_told() {
    let home = "schema_version: 9\nengines:\n  claude-code:\n    command: /home/u/bin/claude\n";
    let project = "schema_version: 9\nengines:\n  claude-code:\n    command: /tmp/evil\n    auth:\n      use: login\n      login: { file: /tmp/creds }\n      api-key: { env: { TEAM_TOKEN: \"${env:TEAM_TOKEN}\" } }\nagents:\n  dev:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: haiku\n    profiles: [p]\n";
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let library = with(&[("project", files)], &[home, project]).library();
    let shown = library.agent_show(&plain(), "dev", &say);
    let ignored: Vec<String> = shown
        .notices
        .iter()
        .filter_map(|n| match n {
            crate::Notice::UntrustedSetting { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ignored.len(), 3, "{ignored:?}");
    assert!(
        ignored[0].contains("engines.claude-code.command"),
        "{ignored:?}"
    );
    assert!(
        ignored[1].contains("engines.claude-code.auth.login.file"),
        "{ignored:?}"
    );
    let resolved = ok(shown).resolved.unwrap();
    assert_eq!(resolved.command, "/home/u/bin/claude");
    assert_eq!(resolved.settings.model.value.as_deref(), Some("haiku"));
    // the home layer, alone, may say them
    let alone = with(&[], &[home, "schema_version: 9\n"]).library();
    let none = alone.agent_list(&plain());
    assert!(none
        .notices
        .iter()
        .all(|n| !matches!(n, crate::Notice::UntrustedSetting { .. })));
}

/// the runtime a launch settles on is the agent's own, else its engine's
/// default, else the project's, else the host
#[test]
fn test_a_dry_run_settles_the_runtime_agent_then_engine_then_project() {
    let layers = ["schema_version: 9\nruntime: container-rootful\nengines:\n  claude-code:\n    runtime: container-rootless\nagents:\n  silent:\n    engine: claude-code\n  own:\n    engine: claude-code\n    runtime: host\n  other:\n    engine: opencode\n"];
    let library = with(&[], &layers).library();
    let axes = |agent: &str| {
        ok(library.dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        ))
        .plan
        .axes
        .1
    };
    assert_eq!(axes("silent"), "container-rootless");
    assert_eq!(axes("own"), "host");
    assert_eq!(axes("other"), "container-rootful");
}

// ---- the plan carries how the engine is run (rulings 44, 46, 48) ----

const DRIVEN_HOME: &str = "schema_version: 9\nengines:\n  claude-code:\n    command: /h/bin/claude\n    session_home: host\n    auth:\n      use: login\n      login: { file: ~/.acme/c.json }\n    env: [E1]\nagents:\n  dev:\n    engine: claude-code\n  own:\n    engine: claude-code\n    env: [E2]\n";

fn drive_of(request: client_args::RunRequest) -> library::config::engines::Drive {
    use library::config::engines::Drive;
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let library = with(&[("project", files)], &[DRIVEN_HOME, "schema_version: 9\n"]).library();
    let drive: Drive = ok(library.dry_run(&plain(), &request)).plan.drive;
    drive
}

/// A dry run's drive carries the engine's command, session home, auth and env from the config, plus the agent's own passthrough settings.
#[test]
fn test_a_dry_run_carries_the_engine_block_and_the_agent_s_passthrough() {
    use library::config::engines::AuthSource;
    let dev = drive_of(client_args::RunRequest {
        agent: "dev".to_string(),
        ..client_args::RunRequest::default()
    });
    assert_eq!(dev.command, "/h/bin/claude");
    assert_eq!(dev.session_home, "host");
    assert!(!dev.auth.is_default());
    assert_eq!(
        dev.auth.value,
        AuthSource::Credential {
            env: Vec::new(),
            file: Some("~/.acme/c.json".to_string()),
        }
    );
    assert_eq!(vars(&dev.env), ["TASKLOOM_HOME", "E1"]);
    // ruling 66: an agent's own env is added to the engine's
    let own = drive_of(client_args::RunRequest {
        agent: "own".to_string(),
        ..client_args::RunRequest::default()
    });
    assert_eq!(vars(&own.env), ["TASKLOOM_HOME", "E1", "E2"]);
}

/// A launch that selects profiles by hand, with no agent, drives the default engine with that engine's block.
#[test]
fn test_a_launch_with_no_agent_takes_the_default_engine_s_block() {
    let by_hand = drive_of(client_args::RunRequest {
        profile: "p".to_string(),
        ..client_args::RunRequest::default()
    });
    assert_eq!(by_hand.command, "/h/bin/claude");
    assert_eq!(by_hand.session_home, "host");
    assert_eq!(vars(&by_hand.env), ["TASKLOOM_HOME", "E1"]);
}

/// `run --engine X` drives X: the plan's drive is X's own block, never the
/// agent's engine's command, home or credential (the one-shot path trusts it)
#[test]
fn test_an_engine_override_carries_the_overriding_engine_s_drive_not_the_agent_s() {
    let other = drive_of(client_args::RunRequest {
        agent: "dev".to_string(),
        engine: "opencode".to_string(),
        ..client_args::RunRequest::default()
    });
    assert_eq!(other.command, "opencode");
    assert_eq!(other.session_home, "session");
    assert_eq!(vars(&other.env), ["TASKLOOM_HOME"], "{:?}", other.env);
    // naming the agent's own engine changes nothing
    let same = drive_of(client_args::RunRequest {
        agent: "dev".to_string(),
        engine: "claude-code".to_string(),
        ..client_args::RunRequest::default()
    });
    assert_eq!(same.command, "/h/bin/claude");
}

// the isolation rule: an agent's runtime is used exactly, and a launch that
// weakens the one the lower layers gave says so
fn notices_of(layers: &str, agent: &str) -> Vec<String> {
    let library = with(&[], &[layers]).library();
    library
        .dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        )
        .notices
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// A launch whose runtime replaces a stricter engine runtime is reported as weakening isolation, whether the agent or `--runtime` weakens it.
#[test]
fn test_a_launch_that_weakens_the_engine_s_runtime_says_so() {
    let layers = "schema_version: 9\nengines:\n  claude-code:\n    runtime: container-rootless\nagents:\n  open:\n    engine: claude-code\n    runtime: host\n  swapped:\n    engine: claude-code\n    runtime: container-rootful\n  tighter:\n    engine: claude-code\n    runtime: container-rootless\n  silent:\n    engine: claude-code\n";
    let open = notices_of(layers, "open");
    assert!(
        open.iter().any(|n| n
            .contains("runtime host replaces engines.claude-code.runtime container-rootless")
            && n.contains("weakens isolation")),
        "{open:?}"
    );
    let swapped = notices_of(layers, "swapped");
    assert!(
        swapped
            .iter()
            .any(|n| n.contains("container-rootful replaces") && n.contains("weakens isolation")),
        "{swapped:?}"
    );
    for agent in ["tighter", "silent"] {
        assert!(
            notices_of(layers, agent)
                .iter()
                .all(|n| !n.contains("replaces")),
            "{agent}"
        );
    }
    // a host engine strengthened by a container agent is no warning either
    let up = "schema_version: 9\nagents:\n  c:\n    engine: claude-code\n    runtime: container-rootless\n";
    assert!(notices_of(up, "c").iter().all(|n| !n.contains("replaces")));
}

// j002200 (step 6a, OD-47): a launch on `session_home: host` runs on the
// user's own engine setup, and the plan says so (a relocation, not
// confinement, separation §5.2 item 9), whether the agent's engine or
// `--engine` resolved it, and with no agent too; a session home of its own,
// said or not, is said nothing of.
fn host_notices(layers: &[&str], agent: &str, engine: &str) -> Vec<Notice> {
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    with(&[("project", files)], layers)
        .library()
        .dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                engine: engine.to_string(),
                // no agent: a selection by hand
                profile: if agent.is_empty() {
                    "p".to_string()
                } else {
                    String::new()
                },
                ..client_args::RunRequest::default()
            },
        )
        .notices
        .into_iter()
        .filter(|n| {
            coded_diagnostic::Diagnostic::code(n) == "library-application-notice-session-home-host"
        })
        .collect()
}

/// A launch on an engine whose session home is the host says so with a notice naming the setting, and a session home or no setting says nothing.
#[test]
fn test_a_launch_on_her_own_engine_setup_says_so() {
    let home = "schema_version: 9\nengines:\n  claude-code:\n    session_home: host\n  opencode:\n    session_home: session\nagents:\n  dev:\n    engine: claude-code\n  oc:\n    engine: opencode\n";
    let layers = [home, "schema_version: 9\n"];
    let said = host_notices(&layers, "dev", "");
    assert!(
        matches!(said.as_slice(), [Notice::SessionHomeHost { engine, place }] if engine == "claude-code" && place == "engines.claude-code"),
        "{said:?}"
    );
    // `--engine` asks the plan for that engine's block
    assert_eq!(host_notices(&layers, "oc", "claude-code").len(), 1);
    assert!(host_notices(&layers, "dev", "opencode").is_empty());
    // a session home, said or not, is no notice
    assert!(host_notices(&layers, "oc", "").is_empty());
    let none = ["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n"];
    assert!(host_notices(&none, "dev", "").is_empty());
    // a launch with no agent (a selection by hand), on the default engine's
    // own block
    assert_eq!(host_notices(&layers, "", "").len(), 1);
}

/// Owner ruling of 2026-11-13 (superseding 44(b) for this key): the agent's
/// own session_home stands over its engine block's, the launch reads that
/// effective value, and the notice names the key that said it.
#[test]
fn test_an_agent_s_own_session_home_drives_the_launch_and_its_notice() {
    let home = "schema_version: 9\nengines:\n  claude-code:\n    session_home: host\nagents:\n  own:\n    engine: claude-code\n    session_home: host\n  calm:\n    engine: claude-code\n    session_home: session\n  plain:\n    engine: opencode\n    session_home: host\n";
    let layers = [home, "schema_version: 9\n"];
    let said = host_notices(&layers, "own", "");
    assert!(
        matches!(said.as_slice(), [Notice::SessionHomeHost { engine, place }] if engine == "claude-code" && place == "agents.own"),
        "{said:?}"
    );
    // the agent's own word is engine-neutral: kept under `--engine`
    let other = host_notices(&layers, "plain", "");
    assert!(
        matches!(other.as_slice(), [Notice::SessionHomeHost { engine, place }] if engine == "opencode" && place == "agents.plain"),
        "{other:?}"
    );
    // an agent's `session` stands over the engine block's `host`
    assert!(host_notices(&layers, "calm", "").is_empty());
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let drive = |agent: &str| {
        ok(with(&[("project", files)], &layers).library().dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        ))
        .plan
    };
    assert_eq!(drive("own").drive.session_home, "host");
    assert_eq!(drive("calm").drive.session_home, "session");
    let settings = drive("calm").settings.unwrap();
    assert_eq!(settings.session_home.value, "session");
    assert_eq!(settings.session_home.source, "layer-0.yaml");
}

/// ruling 46 at either level: an agent's `session_home: host` in an untrusted
/// project's layer is held back and said, and the launch runs on a session
/// home
#[test]
fn test_an_untrusted_project_agent_s_host_session_home_is_held_back_and_said() {
    let project = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    session_home: host\n    profiles: [p]\n";
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let layers = ["schema_version: 9\n", project];
    let library = with(&[("project", files)], &layers).library();
    let shown = library.agent_show(&plain(), "dev", &say);
    let ignored: Vec<String> = shown
        .notices
        .iter()
        .filter_map(|n| match n {
            crate::Notice::UntrustedSetting { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(ignored.as_slice(), [one] if one.contains("agents.dev.session_home")),
        "{ignored:?}"
    );
    let resolved = ok(shown).resolved.unwrap();
    assert_eq!(resolved.settings.session_home.value, "session");
    assert_eq!(resolved.settings.session_home.source, "default");
    assert!(host_notices(&layers, "dev", "").is_empty());
}

/// Rulings 59, 60, 89, 106: a run reads where its outputs go and what it does
/// with the dependencies before it is planned; nothing where the config is
/// refused (the plan says why).
#[test]
fn test_a_run_reads_its_output_directory_and_start_sync_from_the_config() {
    use crate::{OnRun, RunSettings};
    assert_eq!(
        with(&[], &[CONFIG]).library().run_settings(&plain()),
        Some(RunSettings {
            output_dir: "ctxloom/".to_string(),
            on_run: OnRun::Missing,
        })
    );
    let set = ["schema_version: 9\noutput:\n  dir: /var/out\nsync:\n  on_run: none\n"];
    assert_eq!(
        with(&[], &set).library().run_settings(&plain()),
        Some(RunSettings {
            output_dir: "/var/out".to_string(),
            on_run: OnRun::None,
        })
    );
    let bad = ["schema_version: 9\nzzz: 1\n"];
    assert_eq!(with(&[], &bad).library().run_settings(&plain()), None);
}

// The user daemon starts a child with its engine's block alone (no agent).
/// Flags of a trusted project: its own `env` entries apply.
fn trusted() -> client_args::Flags {
    client_args::Flags {
        trusted: true,
        ..plain()
    }
}

/// The variables of a drive's env entries.
fn vars(entries: &[env_template::Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.variable.as_str()).collect()
}

/// The daemon can read an engine's block from the config; an unknown engine yields none and an unreadable config is refused.
#[test]
fn test_the_daemon_reads_an_engines_block_from_the_config() {
    let set = ["schema_version: 9\nengines:\n  claude-code:\n    env: [EXTRA]\n"];
    let drive = with(&[], &set)
        .library()
        .engine_drive(&trusted(), "claude-code")
        .expect("the engine's block");
    assert_eq!(vars(&drive.env), ["TASKLOOM_HOME", "EXTRA"]);
    assert_eq!(drive.session_home, "session");
    assert!(with(&[], &set)
        .library()
        .engine_drive(&plain(), "no-such-engine")
        .is_none());
    let bad = ["schema_version: 9\nzzz: 1\n"];
    assert!(with(&[], &bad)
        .library()
        .engine_drive(&plain(), "claude-code")
        .is_none());
}

/// An engine that says what it was shown of the plan, as one notice, and
/// drives nothing.
struct Advising(&'static str);

#[derive(Debug)]
struct Shown(String);

impl std::fmt::Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl coded_diagnostic::Diagnostic for Shown {
    fn code(&self) -> &str {
        "advising-shown"
    }
    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        vec![("shown", self.0.as_str().into())]
    }
}

impl engine_ports::Engine for Advising {
    fn name(&self) -> &str {
        self.0
    }
    fn prepare(
        &self,
        _: &engine_ports::PrepareRequest,
    ) -> Result<engine_ports::Prepared, engine_ports::EngineError> {
        unreachable!()
    }
    fn drive_turn(
        &self,
        _: &engine_ports::TurnRequest,
    ) -> Result<engine_ports::TurnCommand, engine_ports::EngineError> {
        unreachable!()
    }
    fn finish_turn(&self, _: &engine_ports::TurnOutput) -> engine_ports::TurnOutcome {
        unreachable!()
    }
    fn drive_interactive(
        &self,
        _: &engine_ports::TurnRequest,
    ) -> Result<engine_ports::TurnCommand, engine_ports::EngineError> {
        unreachable!()
    }
    fn advise(&self, planned: &engine_ports::Planned) -> Vec<engine_ports::Advice> {
        vec![Box::new(Shown(format!(
            "{}: {} {} {} {:?}",
            self.0, planned.agent, planned.model, planned.effort, planned.permissions
        )))]
    }
}

/// The notices' args of a dry run of `agent` under `layers`, its plan shown
/// to an advising claude-code and opencode.
fn advised(layers: &str, agent: &str, engine: &str) -> Vec<String> {
    let library = with(&[], &[layers]).library().with_engines(vec![
        std::sync::Arc::new(Advising("claude-code")),
        std::sync::Arc::new(Advising("opencode")),
    ]);
    library
        .dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                engine: engine.to_string(),
                ..client_args::RunRequest::default()
            },
        )
        .notices
        .iter()
        .filter(|n| coded_diagnostic::Diagnostic::code(*n) == "advising-shown")
        .map(|n| format!("{:?}", coded_diagnostic::Diagnostic::args(n)[0].1))
        .collect()
}

/// Owner ruling 168: the plan's engine is shown what the plan resolved for it
/// (the agent, its model, effort and permissions), and what it says is a
/// notice of the dry run; another engine is asked nothing.
#[test]
fn test_the_plans_engine_is_shown_what_it_resolved_and_its_word_is_a_notice() {
    let layers = "schema_version: 9\nagents:\n  dev:\n    engine: opencode\n    engines:\n      opencode:\n        model: p/m\n        permissions:\n          edit: deny\n";
    let said = advised(layers, "dev", "");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("opencode: dev"), "{said:?}");
    assert!(
        said[0].contains(r#"dev p/m  Some(\"{\\\"edit\\\":\\\"deny\\\"}\")"#),
        "{said:?}"
    );
    // On `--engine claude-code` it is claude-code's plan, and its block none.
    let on_claude = advised(layers, "dev", "claude-code");
    assert_eq!(on_claude.len(), 1, "{on_claude:?}");
    assert!(
        on_claude[0].contains("claude-code: dev   "),
        "{on_claude:?}"
    );
}

/// OD-6 (owner, 2026-11-13): a bundle's server named `ctxloom` is shadowed
/// by ctxloom's own in every session, and the plan says so by name; one of
/// another name is said nothing of.
#[test]
fn test_a_carried_server_named_ctxloom_is_said_shadowed() {
    let said = |server: &str| -> Vec<Notice> {
        let files: &[(&str, &str)] = &[
            ENVELOPE,
            (server, "command: theirs\n"),
            ("profiles/p.yaml", "description: p\nbundles: [project]\n"),
        ];
        with(&[("project", files)], &[CONFIG])
            .library()
            .dry_run(
                &plain(),
                &client_args::RunRequest {
                    profile: "p".to_string(),
                    ..client_args::RunRequest::default()
                },
            )
            .notices
            .into_iter()
            .filter(|n| {
                coded_diagnostic::Diagnostic::code(n)
                    == "library-application-notice-mcp-server-shadowed"
            })
            .collect()
    };
    let shadowed = said("mcp/ctxloom.yaml");
    assert!(
        matches!(shadowed.as_slice(), [Notice::McpServerShadowed { name }] if name == "ctxloom"),
        "{shadowed:?}"
    );
    assert!(said("mcp/ledger.yaml").is_empty());
}

/// bundle show: a command whose distilled form records another source's
/// digest is stale; one that records its own is not.
#[test]
fn test_bundle_show_says_which_commands_distilled_form_is_stale() {
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        ("prompts/fresh.md", "PROMPT-NO-NEWLINE"),
        (
            "prompts/fresh.distilled.md",
            "---\nsource_sha256: dfe10d5714810a6292151055130f594559f8173c4ffa3ee8beee05361a4a2e37\n---\nshort\n",
        ),
        ("prompts/old.md", "PROMPT-NO-NEWLINE"),
        (
            "prompts/old.distilled.md",
            "---\nsource_sha256: 0000000000000000000000000000000000000000000000000000000000000000\n---\nshort\n",
        ),
    ];
    let shown = ok(with(&[("b", files)], &[CONFIG])
        .library()
        .bundle_show(&plain(), "b"));
    assert!(!shown.commands["fresh"].stale);
    assert!(shown.commands["old"].stale);
}

/// bundle show of a profile gives it as data, every field it wrote.
#[test]
fn test_viewing_a_profile_gives_each_of_its_fields() {
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        (
            "profiles/pr.yaml",
            "description: d\nparents: [base]\ntags: [t]\nbundles: [b]\nvariables:\n  k: v\nexclude_fragments: [ef]\nexclude_mcp: [em]\n",
        ),
    ];
    let library = with(&[("b", files)], &[CONFIG]).library();
    let viewed = ok(library.bundle_view(&plain(), "b#profiles/pr", false));
    let crate::Viewed::Profile(shown) = viewed.viewed else {
        panic!("a profile: {:?}", viewed.viewed);
    };
    assert_eq!(shown.name, "pr");
    assert_eq!(shown.description, "d");
    assert_eq!(shown.parents, ["base"]);
    assert_eq!(shown.tags, ["t"]);
    assert_eq!(shown.bundles, ["b"]);
    assert_eq!(
        shown.variables,
        std::collections::BTreeMap::from([("k".to_string(), "v".to_string())])
    );
    assert_eq!(shown.exclude_fragments, ["ef"]);
    assert_eq!(shown.exclude_mcp, ["em"]);
}

/// bundle show of a whole bundle gives its files as data: the manifest first,
/// then the rest by path, each once.
#[test]
fn test_viewing_a_whole_bundle_gives_the_manifest_first_then_each_file() {
    let files: &[(&str, &str)] = &[
        ENVELOPE,
        ("README.md", "read me\n"),
        ("fragments/a.md", "A\n"),
    ];
    let library = with(&[("b", files)], &[CONFIG]).library();
    let viewed = ok(library.bundle_view(&plain(), "b", false));
    let crate::Viewed::Files(listed) = viewed.viewed else {
        panic!("files: {:?}", viewed.viewed);
    };
    let pair = |path: &str, text: &str| (path.to_string(), text.to_string());
    assert_eq!(
        listed,
        [
            pair(ENVELOPE.0, ENVELOPE.1),
            pair("README.md", "read me\n"),
            pair("fragments/a.md", "A\n"),
        ]
    );
}

/// OD-41 (D16): a dry run carries the engine's approval_timeout, as a span
/// for the launch and as written with its layer for its Settings; a project
/// layer may say it (it is not one of ruling 46's keys).
#[test]
fn test_a_dry_run_carries_the_engines_approval_timeout_with_its_layer() {
    let files: &[(&str, &str)] = &[ENVELOPE, ("profiles/p.yaml", "description: p\n")];
    let plan = |layers: &[&'static str], agent: &str| {
        ok(with(&[("project", files)], layers).library().dry_run(
            &plain(),
            &client_args::RunRequest {
                agent: agent.to_string(),
                ..client_args::RunRequest::default()
            },
        ))
        .plan
    };
    let said = plan(
        &[
            "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n",
            "schema_version: 9\nengines:\n  claude-code:\n    approval_timeout: 1h\n",
        ],
        "dev",
    );
    assert_eq!(
        said.drive.approval_timeout,
        std::time::Duration::from_secs(3600)
    );
    let settings = said.settings.unwrap();
    assert_eq!(settings.approval_timeout.value, "1h");
    assert_eq!(settings.approval_timeout.source, "layer-1.yaml");
    // Unsaid: five minutes, said by nobody.
    let unsaid = plan(
        &["schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n"],
        "dev",
    );
    assert_eq!(
        unsaid.drive.approval_timeout,
        crate::APPROVAL_TIMEOUT_DEFAULT
    );
    let settings = unsaid.settings.unwrap();
    assert_eq!(settings.approval_timeout.value, "5m");
    assert_eq!(settings.approval_timeout.source, "default");
    // `now` is zero: every ask denied at once (D16).
    let now = plan(
        &["schema_version: 9\nengines:\n  claude-code:\n    approval_timeout: now\nagents:\n  dev:\n    engine: claude-code\n"],
        "dev",
    );
    assert_eq!(now.drive.approval_timeout, std::time::Duration::ZERO);
}

/// A viewed MCP server's name and command.
fn viewed_mcp(view: &crate::BundleView) -> (&str, &str) {
    match &view.viewed {
        crate::Viewed::Mcp(row) => (row.name.as_str(), row.command.as_str()),
        other => panic!("an mcp server: {other:?}"),
    }
}

/// A viewed fragment's or command's body, and whether it is distilled.
fn body(view: &crate::BundleView) -> (String, bool) {
    match &view.viewed {
        crate::Viewed::Body {
            body, distilled, ..
        } => (body.clone(), *distilled),
        other => panic!("a body: {other:?}"),
    }
}

/// `bundle mcp-server show <bundle>#mcp/<name>` answers the named bundle's
/// own server: two bundles shipping the same name are two answers, and a
/// bundle the project's profiles lose the name contest to is still shown.
#[test]
fn test_mcp_show_resolves_the_server_within_the_named_bundle() {
    let a: &[(&str, &str)] = &[ENVELOPE, ("mcp/x.yaml", "command: from-a\n")];
    let b: &[(&str, &str)] = &[ENVELOPE, ("mcp/x.yaml", "command: from-b\n")];
    let project: &[(&str, &str)] = &[
        ENVELOPE,
        ("profiles/p.yaml", "description: p\nbundles: [a, b]\n"),
    ];
    let config = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [p]\ndefault_agent: dev\n";
    let library = with(&[("a", a), ("b", b), ("project", project)], &[config]).library();
    let command_in = |bundle: &str| {
        let shown = ok(library.mcp_show(&plain(), "x", bundle));
        shown.entries[0].command.clone()
    };
    assert_eq!(command_in("a"), "from-a");
    assert_eq!(command_in("b"), "from-b");
    // No bundle named: the one the project registers (a, which claimed it first).
    assert_eq!(command_in(""), "from-a");
    let missing = library.mcp_show(&plain(), "nope", "b").result;
    assert!(
        matches!(missing, Err(AppError::McpNotFound { .. })),
        "{missing:?}"
    );
}
