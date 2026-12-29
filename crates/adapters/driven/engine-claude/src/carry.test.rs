use engine_ports::{
    AuthoredHook, Brings, Engine, ItemKind, Named, PrepareRequest, Reason, SessionHome, Verdict,
};
use surface_ports::{Command, Hook, McpServer, Skill};

use crate::Claude;

fn authored(moment: &str, command: &str) -> AuthoredHook {
    AuthoredHook {
        moment: moment.into(),
        hook: Hook {
            command: command.into(),
            ..Hook::default()
        },
    }
}

fn server(name: &str, command: &str) -> McpServer {
    McpServer {
        name: name.into(),
        command: command.into(),
        ..McpServer::default()
    }
}

fn brings() -> Brings {
    Brings {
        commands: vec![Named::new(
            "b/review",
            Command {
                name: "b/review".into(),
                description: "d".into(),
                body: "REVIEW-BODY".into(),
            },
        )],
        skills: vec![Named::new(
            "b/draw",
            Skill {
                name: "draw".into(),
                description: "d".into(),
                files: Vec::new(),
            },
        )],
        servers: vec![Named::new("b/docs", server("docs", "docs-server"))],
        hooks: vec![
            Named::new("a/fmt", authored("post_file_edit", "fmt-a")),
            Named::new("b/lint", authored("post_file_edit", "lint-b")),
            Named::new("b/no-push", authored("pre_shell", "no-push")),
        ],
    }
}

fn verdict<'a>(carried: &'a engine_ports::Carried, kind: ItemKind, id: &str) -> &'a Verdict {
    &carried
        .answers
        .iter()
        .find(|a| a.kind == kind && a.id == id)
        .unwrap_or_else(|| panic!("no answer for {id}"))
        .verdict
}

fn prepared(carried: &engine_ports::Carried, interactive: bool) -> engine_ports::Prepared {
    Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".into(),
            context: "c".into(),
            offered: Vec::new(),
            interactive,
            cwd: Some("/p".into()),
            existing: Default::default(),
            permissions: None,
            session_home: SessionHome::Session,
            surfaces: carried.surfaces.clone(),
        })
        .unwrap()
}

fn file<'a>(prepared: &'a engine_ports::Prepared, rel: &str) -> String {
    let file = prepared
        .files
        .iter()
        .find(|f| f.rel == rel)
        .unwrap_or_else(|| panic!("no file {rel}"));
    String::from_utf8(file.bytes.clone()).unwrap()
}

/// A role whose items Claude Code can all carry is given all of them, and each is answered as given.
#[test]
fn test_every_item_claude_can_carry_is_given() {
    let carried = Claude::new().carry(&brings());
    assert_eq!(carried.answers.len(), 6);
    assert!(carried.answers.iter().all(|a| a.verdict == Verdict::Given));
}

/// The items are written into the worker's own home: the hooks side by side in the settings file the launch names, the server in the MCP
/// file, the command under `commands/`; never a file of the project.
#[test]
fn test_the_items_are_written_into_the_workers_own_home() {
    let prepared = prepared(&Claude::new().carry(&brings()), false);
    let hooks = file(&prepared, "ctxloom-hooks.json");
    let fmt = hooks.find("fmt-a").unwrap();
    let lint = hooks.find("lint-b").unwrap();
    assert!(fmt < lint, "the order handed over: {hooks}");
    assert!(hooks.contains("no-push"), "{hooks}");
    assert!(file(&prepared, "ctxloom-mcp.json").contains("docs-server"));
    assert!(prepared
        .files
        .iter()
        .any(|f| f.rel == "commands/b/review.md" || f.rel.starts_with("commands/")));
    assert!(
        prepared.workspace_files.is_empty(),
        "nothing goes into the project"
    );
}

/// AGENT-CARRY-001: a hook narrowed to a tool that Claude has none of is not given, with why and by name, and the rest is still given.
#[test]
fn test_a_hook_with_a_tool_claude_has_none_of_is_not_given_and_says_why() {
    let mut b = brings();
    let mut web = authored("pre_tool", "web-guard");
    web.hook.tool = "web".into();
    b.hooks.push(Named::new("c/web", web));
    let carried = Claude::new().carry(&b);
    let Verdict::NotGiven(gap) = verdict(&carried, ItemKind::Hook, "c/web") else {
        panic!("{carried:?}")
    };
    assert_eq!(gap.reason, Reason::NoSuchTool { tool: "web".into() });
    assert_eq!(gap.engine, "claude-code");
    assert!(gap.guard, "before a tool can forbid");
    assert_eq!(verdict(&carried, ItemKind::Hook, "a/fmt"), &Verdict::Given);
    let hooks = file(&prepared(&carried, false), "ctxloom-hooks.json");
    assert!(!hooks.contains("web-guard"), "{hooks}");
    assert!(hooks.contains("fmt-a"));
}

/// A hook at a moment that does not exist is not given, and is not a guard (its place says nothing of forbidding).
#[test]
fn test_a_hook_at_no_moment_is_not_given_and_is_no_guard() {
    let mut b = brings();
    b.hooks
        .push(Named::new("c/odd", authored("tea_time", "odd")));
    let carried = Claude::new().carry(&b);
    let Verdict::NotGiven(gap) = verdict(&carried, ItemKind::Hook, "c/odd") else {
        panic!()
    };
    assert_eq!(
        gap.reason,
        Reason::NoSuchMoment {
            moment: "tea_time".into()
        }
    );
    assert!(!gap.guard);
}

/// A server with nothing to start or reach, and one that ctxloom's own replaces, are not given: nothing is dropped in silence.
#[test]
fn test_a_server_that_cannot_run_or_is_replaced_is_not_given() {
    let mut b = brings();
    b.servers.push(Named::new("c/empty", server("empty", "")));
    b.servers.push(Named::new("c/ours", server("ctxloom", "x")));
    let carried = Claude::new().carry(&b);
    let reason = |id| match verdict(&carried, ItemKind::Server, id) {
        Verdict::NotGiven(n) => n.reason.clone(),
        Verdict::Given => panic!("{id} was given"),
    };
    assert_eq!(reason("c/empty"), Reason::ServerWithoutCommandOrUrl);
    assert_eq!(
        reason("c/ours"),
        Reason::ReplacedByOwn {
            name: "ctxloom".into()
        }
    );
    assert_eq!(
        verdict(&carried, ItemKind::Server, "b/docs"),
        &Verdict::Given
    );
}

/// A server's secret is in no argument list, no `Debug`, no answer and no error: it is only in the home's own private file, where Claude
/// reads it.
#[test]
fn test_a_servers_secret_is_in_no_argument_list_no_debug_and_no_answer() {
    const SECRET: &str = "s3cret-token-VALUE";
    let mut b = brings();
    b.servers[0]
        .item
        .env
        .insert("API_TOKEN".into(), SECRET.into());
    b.servers[0]
        .item
        .headers
        .insert("Authorization".into(), format!("Bearer {SECRET}"));
    let carried = Claude::new().carry(&b);
    let prepared = prepared(&carried, false);
    let request = engine_ports::TurnRequest {
        prompt: "p".into(),
        home: "/h".into(),
        context_path: "/h/ctxloom-context.md".into(),
        resume: None,
        env: Default::default(),
        user_home: None,
        cwd: Some("/p".into()),
        model: String::new(),
        effort: String::new(),
        settings: Default::default(),
        approval_prompt: true,
    };
    let turn = Claude::new().drive_turn(&request).unwrap();
    let terminal = Claude::new().drive_interactive(&request).unwrap();
    let everywhere = format!(
        "{b:?} {carried:?} {prepared:?} {:?} {:?} {:?} {:?}",
        turn.args, terminal.args, turn.env, terminal.env
    );
    assert!(!everywhere.contains(SECRET), "{everywhere}");
    assert!(
        file(&prepared, "ctxloom-mcp.json").contains(SECRET),
        "Claude reads it from its own home"
    );
    let mode = prepared
        .files
        .iter()
        .find(|f| f.rel == "ctxloom-mcp.json")
        .unwrap();
    assert!(!mode.executable);
}

/// AGENT-TRUST-001: Claude Code's own switch leaves the project's settings out and keeps the person's own (`--setting-sources user`), and
/// not `--strict-mcp-config`, which would take the servers of her plugins as well.
#[test]
fn test_claudes_switch_keeps_the_persons_own_settings_and_names_the_project_files_it_leaves_out() {
    let switch = Claude::new().without_project_settings().unwrap();
    assert_eq!(switch.args, ["--setting-sources", "user"]);
    assert!(!switch.args.contains(&"--strict-mcp-config".to_string()));
    for file in [".mcp.json", ".claude/"] {
        assert!(switch.leaves_out.iter().any(|f| f == file), "{file}");
    }
}

fn project_files(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// `project trust` shows what the project's own files would have Claude run: each server, each hook command, each plugin it switches on,
/// and the permissions it allows.
#[test]
fn test_what_the_projects_own_files_would_run_is_listed() {
    let lines = Claude::new().project_runs(&project_files(&[
        (
            ".mcp.json",
            r#"{"mcpServers":{"docs":{"command":"docs-server","args":["--x"]},"web":{"type":"http","url":"https://e.test/mcp"}}}"#,
        ),
        (
            ".claude/settings.json",
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"make setup"}]}]},"enabledPlugins":{"words@mk":true,"off@mk":false},"permissions":{"allow":["Bash(make:*)"]}}"#,
        ),
    ]));
    for want in [
        ".mcp.json: server docs: docs-server --x",
        ".mcp.json: server web: https://e.test/mcp",
        ".claude/settings.json: hook SessionStart: make setup",
        ".claude/settings.json: plugin words@mk",
        ".claude/settings.json: allows Bash(make:*)",
    ] {
        assert!(
            lines.iter().any(|l| l.ends_with(want)),
            "{want} in {lines:?}"
        );
    }
    assert!(!lines.iter().any(|l| l.contains("off@mk")), "{lines:?}");
}

/// A file that is not JSON is named as one that cannot be read, so it is not passed over as one that runs nothing.
#[test]
fn test_a_project_file_that_cannot_be_read_is_named() {
    let lines = Claude::new().project_runs(&project_files(&[(".mcp.json", "not json")]));
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains(".mcp.json") && lines[0].contains("cannot be read"),
        "{lines:?}"
    );
}
