use super::*;

fn hook(name: &str, moment: &str) -> Hook {
    Hook {
        name: name.into(),
        moment: moment.into(),
        tool: None,
        matcher: None,
        on_failure: None,
    }
}

/// Several hooks for one moment, from several bundles: all are given, none replaces another, in the order handed over.
#[test]
fn test_several_hooks_for_one_moment_are_all_placed_in_the_order_handed_over() {
    let hooks = [
        hook("a/fmt", "post_file_edit"),
        hook("b/lint", "post_file_edit"),
        hook("a/other", "turn_end"),
        hook("c/audit", "post_file_edit"),
    ];
    let placed = place(Engine::ClaudeCode, &hooks);
    assert_eq!(placed.gaps, vec![]);
    let order: Vec<usize> = placed.entries.iter().map(|e| e.hook).collect();
    assert_eq!(order, vec![0, 1, 2, 3]);
    assert!(placed.entries[..2].iter().all(|e| e.event == "PostToolUse"));
}

/// The moments land where Claude Code reads them, with the matcher of the moment.
#[test]
fn test_every_moment_has_the_event_and_matcher_claude_code_reads() {
    let want = [
        ("session_start", "SessionStart", None),
        ("session_end", "SessionEnd", None),
        ("turn_start", "UserPromptSubmit", None),
        ("turn_end", "Stop", None),
        ("pre_tool", "PreToolUse", None),
        ("pre_shell", "PreToolUse", Some("Bash|PowerShell")),
        ("post_tool", "PostToolUse", None),
        (
            "post_file_edit",
            "PostToolUse",
            Some("Edit|Write|MultiEdit|NotebookEdit"),
        ),
        ("permission_ask", "PermissionRequest", None),
    ];
    assert_eq!(want.len(), Moment::ALL.len());
    for (moment, event, matcher) in want {
        let placed = place(Engine::ClaudeCode, &[hook("h", moment)]);
        assert_eq!(placed.entries.len(), 1, "{moment}");
        assert_eq!(placed.entries[0].event, event, "{moment}");
        assert_eq!(placed.entries[0].matcher.as_deref(), matcher, "{moment}");
    }
}

/// A tool class narrows the hook; the engine's own matcher wins over a class; a moment with no tool takes no matcher.
#[test]
fn test_a_class_narrows_a_matcher_wins_and_a_turns_end_has_none() {
    let mut narrowed = hook("h", "pre_tool");
    narrowed.tool = Some("shell".into());
    let mut own = hook("h", "pre_tool");
    own.tool = Some("shell".into());
    own.matcher = Some("Read".into());
    let mut turn = hook("h", "turn_end");
    turn.tool = Some("skill".into());
    let placed = place(Engine::ClaudeCode, &[narrowed, own, turn]);
    assert_eq!(
        placed.entries[0].matcher.as_deref(),
        Some("Bash|PowerShell")
    );
    assert_eq!(placed.entries[1].matcher.as_deref(), Some("Read"));
    assert_eq!(placed.entries[2].matcher, None);
}

/// A hook the engine cannot carry is a gap that names it and says why, and the others are still placed.
#[test]
fn test_a_hook_that_cannot_be_carried_is_a_gap_by_name_and_the_rest_are_placed() {
    let mut no_tool = hook("a/web", "pre_tool");
    no_tool.tool = Some("web".into());
    let hooks = [
        hook("a/ok", "pre_shell"),
        no_tool,
        hook("b/odd", "tea_time"),
    ];
    let placed = place(Engine::ClaudeCode, &hooks);
    assert_eq!(placed.entries.len(), 1);
    assert_eq!(
        placed.gaps,
        vec![
            Gap {
                hook: 1,
                name: "a/web".into(),
                kind: GapKind::NoSuchTool { tool: "web".into() },
                can_forbid: true,
            },
            Gap {
                hook: 2,
                name: "b/odd".into(),
                kind: GapKind::NoSuchMoment {
                    moment: "tea_time".into()
                },
                can_forbid: false,
            },
        ]
    );
}

/// A hook can forbid something by its place: before a tool, before a shell command, at an ask; no other.
#[test]
fn test_only_before_a_tool_before_a_shell_and_at_an_ask_can_forbid() {
    let forbidding: Vec<&str> = Moment::ALL
        .into_iter()
        .filter(|m| m.can_forbid())
        .map(Moment::name)
        .collect();
    assert_eq!(forbidding, ["pre_tool", "pre_shell", "permission_ask"]);
}

/// `deny` is the engine's block on failure; allow and not set are not.
#[test]
fn test_deny_blocks_on_failure_and_allow_or_not_set_does_not() {
    let mut deny = hook("d", "pre_shell");
    deny.on_failure = Some(OnFailure::Deny);
    let mut allow = hook("a", "pre_shell");
    allow.on_failure = Some(OnFailure::Allow);
    let unset = hook("u", "pre_shell");
    let placed = place(Engine::ClaudeCode, &[deny, allow, unset]);
    let blocks: Vec<bool> = placed.entries.iter().map(|e| e.block_on_failure).collect();
    assert_eq!(blocks, [true, false, false]);
}

/// The crate names nothing of ctxloom: it has no dependency of any kind, so that it can move into a hooks manager unchanged.
#[test]
fn test_the_crate_has_no_dependency() {
    let manifest = include_str!("../Cargo.toml");
    let after = |header: &str| {
        manifest.split_once(header).map(|(_, rest)| {
            rest.lines()
                .take_while(|l| !l.starts_with('['))
                .collect::<Vec<_>>()
        })
    };
    assert!(manifest.contains("[lints]"));
    for table in [
        "[dependencies]",
        "[build-dependencies]",
        "[dev-dependencies]",
    ] {
        let lines = after(table).unwrap_or_default();
        assert!(
            lines.iter().all(|l| l.trim().is_empty()),
            "{table} is not empty: {lines:?}"
        );
    }
}
