use std::collections::BTreeMap;

use surface_ports::{Hook, SkillFile};

use super::*;

fn plan(kind: Kind, inputs: &Inputs) -> Planned {
    Claude::new().plan(kind, inputs).unwrap()
}

fn ops(planned: &Planned) -> Vec<JsonOp> {
    match planned.claims.as_slice() {
        [Claim::Json { ops, .. }] => ops.clone(),
        other => panic!("{other:?}"),
    }
}

/// The context is planned as a section of `CLAUDE.md`, or of the context file the inputs name instead.
#[test]
fn test_the_context_is_a_section_of_claude_md_or_the_file_asked_for() {
    let inputs = Inputs {
        context: "ctx".into(),
        ..Inputs::default()
    };
    assert_eq!(
        plan(Kind::Context, &inputs).claims,
        vec![Claim::Section {
            path: "CLAUDE.md".into(),
            text: "ctx".into()
        }]
    );
    let named = Inputs {
        context_file: Some("docs/AGENTS.md".into()),
        ..inputs
    };
    assert_eq!(
        plan(Kind::Context, &named).claims[0].path(),
        "docs/AGENTS.md"
    );
}

/// Each MCP server is a `mcpServers` entry (stdio command, args and env, or an http url with headers), and with no servers no file claim is made.
#[test]
fn test_each_server_is_an_entry_under_mcp_servers_and_none_conjures_no_file() {
    assert!(plan(Kind::Mcp, &Inputs::default()).claims.is_empty());
    let inputs = Inputs {
        mcp: vec![
            McpServer {
                name: "tool".into(),
                command: "tool-cmd".into(),
                args: vec!["--flag".into()],
                env: BTreeMap::from([("K".to_string(), "V".to_string())]),
                ..McpServer::default()
            },
            McpServer {
                name: "remote".into(),
                url: "https://x.example/mcp".into(),
                headers: BTreeMap::from([("A".to_string(), "b".to_string())]),
                ..McpServer::default()
            },
        ],
        ..Inputs::default()
    };
    let ops = ops(&plan(Kind::Mcp, &inputs));
    let entry = |i: usize| match &ops[i] {
        JsonOp::Set { path, value } => (path.clone(), value.pretty()),
        other => panic!("{other:?}"),
    };
    assert_eq!(entry(0).0, vec!["mcpServers", "tool"]);
    assert_eq!(
        entry(0).1,
        Json::parse(r#"{"command":"tool-cmd","args":["--flag"],"env":{"K":"V"}}"#)
            .unwrap()
            .pretty()
    );
    assert_eq!(
        entry(1).1,
        Json::parse(r#"{"type":"http","url":"https://x.example/mcp","headers":{"A":"b"}}"#)
            .unwrap()
            .pretty()
    );
}

/// The settings are the statusline command and each denied tool pushed once to `permissions.deny`, with blank and repeated tools dropped, and nothing at all when neither is set.
#[test]
fn test_the_statusline_and_each_denied_tool_once_are_the_settings() {
    assert!(plan(Kind::Settings, &Inputs::default()).claims.is_empty());
    let inputs = Inputs {
        statusline: true,
        deny_tools: vec!["Bash".into(), "".into(), "Bash".into(), "Edit".into()],
        ..Inputs::default()
    };
    let ops = ops(&plan(Kind::Settings, &inputs));
    assert_eq!(ops.len(), 3);
    assert!(matches!(&ops[0], JsonOp::SetCommand { path, value }
        if path == &["statusLine"] && value.get("command").and_then(Json::as_str) == Some("ctxloom hook claude-code execute statusline")));
    assert!(matches!(&ops[0], JsonOp::SetCommand { value, .. }
        if value.get("refreshInterval") == Some(&Json::Number(STATUSLINE_REFRESH_SECONDS.to_string()))));
    assert!(matches!(&ops[1], JsonOp::Push { path, .. } if path == &["permissions", "deny"]));
}

/// Hooks are claims on `.claude/settings.json`, and no hooks claim anything.
#[test]
fn test_hooks_are_claims_on_the_same_settings_file() {
    let mut hooks = BTreeMap::new();
    hooks.insert(
        "session_start".to_string(),
        vec![Hook {
            command: "echo hi".into(),
            ..Hook::default()
        }],
    );
    let planned = plan(
        Kind::Hooks,
        &Inputs {
            hooks,
            ..Inputs::default()
        },
    );
    assert_eq!(planned.claims[0].path(), ".claude/settings.json");
    assert!(plan(Kind::Hooks, &Inputs::default()).claims.is_empty());
}

/// Commands and skills land as files under `.claude/commands` and `.claude/skills`.
#[test]
fn test_commands_and_skills_are_files_under_the_claude_directory() {
    let inputs = Inputs {
        commands: vec![surface_ports::Command {
            name: "b/c".into(),
            description: String::new(),
            body: "x".into(),
        }],
        skills: vec![surface_ports::Skill {
            name: "s".into(),
            description: "d".into(),
            files: vec![SkillFile {
                path: "SKILL.md".into(),
                bytes: vec![],
                executable: false,
            }],
        }],
        ..Inputs::default()
    };
    assert_eq!(
        plan(Kind::Commands, &inputs).claims[0].path(),
        ".claude/commands/b-c.md"
    );
    assert_eq!(
        plan(Kind::Skills, &inputs).claims[0].path(),
        ".claude/skills/s/SKILL.md"
    );
}

struct Files(BTreeMap<String, Vec<u8>>);

impl SurfaceStore for Files {
    fn deliver(
        &self,
        _: &str,
        _: &str,
        _: Kind,
        _: &[Claim],
        _: bool,
    ) -> Result<surface_ports::Delivered, SurfaceError> {
        unreachable!()
    }
    fn release(
        &self,
        _: &str,
        _: &str,
        _: Kind,
        _: bool,
    ) -> Result<surface_ports::Released, SurfaceError> {
        unreachable!()
    }
    fn claimed(&self, _: &str, _: &str) -> Result<Vec<Kind>, SurfaceError> {
        unreachable!()
    }
    fn read(&self, _: &str, rel: &str) -> Result<Option<Vec<u8>>, SurfaceError> {
        Ok(self.0.get(rel).cloned())
    }
    fn read_absolute(&self, _: &str) -> Result<Option<Vec<u8>>, SurfaceError> {
        unreachable!()
    }
    fn inspect(&self, _: &str) -> Result<surface_ports::Inspected, SurfaceError> {
        unreachable!()
    }
}

/// Wiring is detected from the files on disk: ctxloom's hook and statusline entries and MCP server count, while another tool's statusline does not count as ctxloom's.
#[test]
fn test_the_wiring_is_read_off_the_files_not_the_record() {
    let none = Claude::new().wiring(&Files(BTreeMap::new()), "t").unwrap();
    assert_eq!(none, Wiring::default());
    let settings = r#"{"statusLine":{"type":"command","command":"ctxloom hook claude-code execute statusline"},"hooks":{"SessionStart":[{"hooks":[{"command":"ctxloom","args":["hook","claude-code","execute","SessionStart"]}]}]}}"#;
    let mcp = r#"{"mcpServers":{"ctxloom":{"command":"x"}}}"#;
    let files = Files(BTreeMap::from([
        (
            ".claude/settings.json".to_string(),
            settings.as_bytes().to_vec(),
        ),
        (".mcp.json".to_string(), mcp.as_bytes().to_vec()),
    ]));
    assert_eq!(
        Claude::new().wiring(&files, "t").unwrap(),
        Wiring {
            settings_exists: true,
            hooks_present: true,
            statusline: true,
            mcp_present: true
        }
    );
    let theirs = Files(BTreeMap::from([(
        ".claude/settings.json".to_string(),
        br#"{"statusLine":{"type":"command","command":"ccusage"}}"#.to_vec(),
    )]));
    let wiring = Claude::new().wiring(&theirs, "t").unwrap();
    assert!(wiring.settings_exists && !wiring.statusline && !wiring.hooks_present);
}

/// The statusline command is the engine's `statusline` hook, and the old `hook hud` command is stale and no longer counts as ctxloom's wiring.
#[test]
fn test_the_statusline_is_the_engines_statusline_hook() {
    assert_eq!(
        statusline("ctxloom"),
        "ctxloom hook claude-code execute statusline"
    );
    let old = Files(BTreeMap::from([(
        ".claude/settings.json".to_string(),
        br#"{"statusLine":{"type":"command","command":"ctxloom hook hud"}}"#.to_vec(),
    )]));
    assert!(!Claude::new().wiring(&old, "t").unwrap().statusline);
}

/// The engine is named `claude-code` and carries every surface kind.
#[test]
fn test_the_engine_carries_every_kind_under_its_name() {
    let claude = Claude::new();
    assert_eq!(claude.name(), "claude-code");
    assert!(Kind::ALL.iter().all(|k| claude.carries(*k)));
}

/// Claude takes its context and every surface kind at launch.
#[test]
fn test_claude_takes_its_context_at_launch() {
    assert!(Claude::new().context_rides_launch());
    // Owner ruling 2026-11-12: everything rides claude's launch.
    for kind in Kind::ALL {
        assert!(Claude::new().rides_launch(kind), "{kind:?}");
    }
}

/// What claude is told to run at rest is the program the engine was told to call, by its file name, and only that program's entries count as its wiring.
#[test]
fn test_a_claude_calling_another_program_installs_and_reads_that_programs_callbacks() {
    let claude = Claude::calling("ctxloom-other");
    let mut hooks = BTreeMap::new();
    hooks.insert(
        "session_start".to_string(),
        vec![Hook {
            command: "ctxloom".to_string(),
            args: vec!["hook".to_string(), "session-start".to_string()],
            ..Hook::default()
        }],
    );
    let inputs = Inputs {
        hooks,
        statusline: true,
        ..Inputs::default()
    };
    let hooked = ops(&claude.plan(Kind::Hooks, &inputs).unwrap());
    let [JsonOp::HookEntry { value, .. }] = hooked.as_slice() else {
        panic!("{hooked:?}")
    };
    assert_eq!(
        value.get("command").and_then(Json::as_str),
        Some("ctxloom-other")
    );
    let set = ops(&claude.plan(Kind::Settings, &inputs).unwrap());
    let [JsonOp::SetCommand { value, .. }] = set.as_slice() else {
        panic!("{set:?}")
    };
    assert_eq!(
        value.get("command").and_then(Json::as_str),
        Some("ctxloom-other hook claude-code execute statusline")
    );
    assert_eq!(
        statusline("ctxloom-other"),
        "ctxloom-other hook claude-code execute statusline"
    );
    let settings = r#"{"statusLine":{"type":"command","command":"ctxloom-other hook claude-code execute statusline"},"hooks":{"SessionStart":[{"hooks":[{"command":"ctxloom-other","args":["hook","claude-code","execute","SessionStart"]}]}]}}"#;
    let files = Files(BTreeMap::from([(
        ".claude/settings.json".to_string(),
        settings.as_bytes().to_vec(),
    )]));
    let wiring = claude.wiring(&files, "t").unwrap();
    assert!(wiring.hooks_present && wiring.statusline, "{wiring:?}");
    let theirs = Claude::new().wiring(&files, "t").unwrap();
    assert!(
        !theirs.hooks_present && !theirs.statusline,
        "another binary's entries are not ctxloom's wiring: {theirs:?}"
    );
}

/// Claude reads `${NAME}` (and `${NAME:-default}`) in a server's args, env, url and headers itself when it starts the server, so a reference of ctxloom's is written in that spelling and no value is written into the file.
#[test]
fn test_an_env_reference_in_a_server_is_written_in_claudes_own_spelling() {
    let inputs = Inputs {
        mcp: vec![
            McpServer {
                name: "tool".into(),
                command: "tool-cmd".into(),
                args: vec!["--key".into(), "${env:API_KEY}".into(), "plain".into()],
                env: BTreeMap::from([
                    ("TOKEN".to_string(), "${env:API_KEY}".to_string()),
                    ("HOST".to_string(), "${env:HOST:-localhost}".to_string()),
                    ("LEVEL".to_string(), "cost $5 a$$b".to_string()),
                ]),
                ..McpServer::default()
            },
            McpServer {
                name: "remote".into(),
                url: "https://h.example/mcp?k=${env:API_KEY}".into(),
                headers: BTreeMap::from([(
                    "Authorization".to_string(),
                    "Bearer ${env:API_KEY}".to_string(),
                )]),
                ..McpServer::default()
            },
        ],
        ..Inputs::default()
    };
    let ops = ops(&plan(Kind::Mcp, &inputs));
    let entry = |i: usize| match &ops[i] {
        JsonOp::Set { value, .. } => value.pretty(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        entry(0),
        Json::parse(
            r#"{"command":"tool-cmd","args":["--key","${API_KEY}","plain"],"env":{"HOST":"${HOST:-localhost}","LEVEL":"cost $5 a$$b","TOKEN":"${API_KEY}"}}"#
        )
        .unwrap()
        .pretty()
    );
    assert_eq!(
        entry(1),
        Json::parse(
            r#"{"type":"http","url":"https://h.example/mcp?k=${API_KEY}","headers":{"Authorization":"Bearer ${API_KEY}"}}"#
        )
        .unwrap()
        .pretty()
    );
}

/// A default Claude cannot read back (it keeps only the text before a second `:-`) is not spelled: the value stays as written.
#[test]
fn test_a_default_claude_would_mangle_is_left_as_written() {
    for odd in ["${env:A:-x:-y}", "pre ${env:B} ${env:A:-x:-y}"] {
        assert_eq!(native_variable_in(odd), odd, "{odd}");
    }
    assert_eq!(native_variable_in("${env:A:-x y}"), "${A:-x y}");
}

/// Claude's spelling of a read, with a default where the default can be said.
#[test]
fn test_claudes_spelling_has_a_default_only_where_it_can_say_one() {
    assert_eq!(
        native_variable("API_KEY", None).as_deref(),
        Some("${API_KEY}")
    );
    assert_eq!(
        native_variable("HOST", Some("localhost")).as_deref(),
        Some("${HOST:-localhost}")
    );
    assert_eq!(native_variable("HOST", Some("a}b")), None);
}

fn native_variable_in(text: &str) -> String {
    engine_ports::native_references(text, super::OPENER, &native_variable)
}

/// The claude layer pins the native binary by version and checksum, verifies it, and stops
/// self-updates.
#[test]
fn the_claude_layer_pins_the_native_binary_by_checksum_and_stops_updates() {
    assert!(CONTAINERFILE.contains("ARG CLAUDE_VERSION=2.1.334\n"));
    assert!(CONTAINERFILE.contains(
        "ARG CLAUDE_SHA256=38f89b5acce0c658cd0145adb53b27bcd26fa046f068d858f2df98c9f0467b05\n"
    ));
    assert!(CONTAINERFILE.contains("sha256sum -c -"));
    assert!(CONTAINERFILE.contains("ENV DISABLE_UPDATES=1\n"));
    assert!(CONTAINERFILE.contains("FROM ${BASE_IMAGE}\n"));
}
