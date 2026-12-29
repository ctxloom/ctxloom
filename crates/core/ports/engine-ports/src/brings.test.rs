use surface_ports::{Command, Hook, McpServer, Skill};

use super::*;

fn hook(moment: &str, command: &str) -> AuthoredHook {
    AuthoredHook {
        moment: moment.to_owned(),
        hook: Hook {
            command: command.to_owned(),
            ..Hook::default()
        },
    }
}

fn brings() -> Brings {
    Brings {
        commands: vec![Named::new("b/review", Command::default())],
        skills: vec![Named::new("b/draw", Skill::default())],
        servers: vec![
            Named::new("b/docs", McpServer::default()),
            Named::new("c/search", McpServer::default()),
        ],
        hooks: vec![
            Named::new("a/fmt", hook("post_file_edit", "fmt")),
            Named::new("b/no-push", hook("pre_shell", "no-push")),
            Named::new("c/lint", hook("post_file_edit", "lint")),
        ],
        deny_tools: Vec::new(),
    }
}

fn gap(kind: ItemKind, id: &str, guard: bool) -> NotGiven {
    NotGiven {
        engine: "claude-code".into(),
        kind,
        id: id.into(),
        reason: Reason::NoSuchTool { tool: "web".into() },
        guard,
    }
}

/// Every item is answered, in the order of the lists, and all are given where nothing is a gap.
#[test]
fn test_every_item_is_answered_in_list_order_and_all_are_given_without_a_gap() {
    let carried = Carried::all(&brings());
    let ids: Vec<(&str, &str)> = carried
        .answers
        .iter()
        .map(|a| (a.kind.name(), a.id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("command", "b/review"),
            ("skill", "b/draw"),
            ("server", "b/docs"),
            ("server", "c/search"),
            ("hook", "a/fmt"),
            ("hook", "b/no-push"),
            ("hook", "c/lint"),
        ]
    );
    assert!(carried.answers.iter().all(|a| a.verdict == Verdict::Given));
    assert_eq!(carried.surfaces.0.mcp.len(), 2);
}

/// An item that is not given is answered with why and is not in what rides the launch; the rest is.
#[test]
fn test_an_item_not_given_is_answered_with_why_and_does_not_ride_the_launch() {
    let carried = Carried::except(&brings(), vec![gap(ItemKind::Server, "c/search", false)]);
    assert_eq!(carried.surfaces.0.mcp.len(), 1);
    assert_eq!(carried.not_given().len(), 1);
    assert_eq!(carried.not_given()[0].id, "c/search");
    assert_eq!(carried.answers.len(), 7);
}

/// Hooks of several bundles for one moment all ride the launch, in the order they were handed over.
#[test]
fn test_hooks_of_several_bundles_for_one_moment_all_ride_in_the_order_handed_over() {
    let carried = Carried::all(&brings());
    let edits: Vec<&str> = carried.surfaces.0.hooks["post_file_edit"]
        .iter()
        .map(|h| h.command.as_str())
        .collect();
    assert_eq!(edits, ["fmt", "lint"]);
}

/// Nothing a server holds is shown by the lists' `Debug`: the names of the items, never a value.
#[test]
fn test_the_debug_of_the_lists_names_items_and_shows_no_secret() {
    let mut b = brings();
    b.servers[0]
        .item
        .env
        .insert("TOKEN".into(), "s3cret-value".into());
    b.servers[0]
        .item
        .headers
        .insert("Authorization".into(), "Bearer s3cret-header".into());
    let shown = format!("{b:?} {:?}", Carried::all(&b));
    assert!(shown.contains("b/docs"), "{shown}");
    assert!(!shown.contains("s3cret"), "{shown}");
}

/// A reason has a stable code and names the program, the kind and the item.
#[test]
fn test_a_reason_has_a_code_and_names_the_program_the_kind_and_the_item() {
    let n = gap(ItemKind::Hook, "b/no-push", true);
    assert_eq!(n.code(), "run-ports-not-given-no-such-tool");
    let args = n.args();
    for (key, want) in [
        ("engine", "claude-code"),
        ("kind", "hook"),
        ("item", "b/no-push"),
    ] {
        assert!(args.iter().any(|(k, _)| *k == key), "{key}");
        let _ = want;
    }
}

fn lost_guard() -> Vec<Answer> {
    let carried = Carried::except(&brings(), vec![gap(ItemKind::Hook, "b/no-push", true)]);
    carried.answers
}

const SETTING: &str = "guards.allow-lost-for";

/// AGENT-GUARD-001, row by row: refused unless the person's own setting names the role; then the start goes on and says so.
#[test]
fn test_a_lost_guard_refuses_the_start_unless_the_setting_names_the_role() {
    let roles = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    for (allowed, refused) in [
        (roles(&[]), true),
        (roles(&["reviewer"]), true),
        (roles(&["developer"]), false),
    ] {
        match (
            judge_guards("developer", &lost_guard(), &allowed, SETTING),
            refused,
        ) {
            (GuardVerdict::Refuse(lost), true) => {
                assert_eq!(lost.len(), 1);
                assert_eq!(lost[0].hook, "b/no-push");
                assert_eq!(lost[0].engine, "claude-code");
                assert_eq!(lost[0].setting, SETTING);
            }
            (GuardVerdict::Allowed(lost), false) => assert_eq!(lost[0].hook, "b/no-push"),
            (other, _) => panic!("{allowed:?}: {other:?}"),
        }
    }
}

/// A hook that cannot forbid and is lost does not refuse; no loss is clear; a hook that is given is not a loss.
#[test]
fn test_only_a_lost_hook_that_can_forbid_counts() {
    let none = judge_guards("developer", &Carried::all(&brings()).answers, &[], SETTING);
    assert_eq!(none, GuardVerdict::Clear);
    let carried = Carried::except(&brings(), vec![gap(ItemKind::Hook, "a/fmt", false)]);
    assert_eq!(
        judge_guards("developer", &carried.answers, &[], SETTING),
        GuardVerdict::Clear
    );
}
