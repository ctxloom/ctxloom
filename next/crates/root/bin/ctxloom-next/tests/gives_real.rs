//! A real agent (Haiku) behind our own runner and daemon, in a project whose role brings a command, a skill, a server and two hooks for
//! one moment, and whose folder has a CLAUDE.md. Two prompts in all:
//!
//! 1. before the person has trusted the project: the agent is asked for the code word of CLAUDE.md and whether it has the server (it must
//!    not: the program is started without the project's own settings, and the server is held back), and no hook runs;
//! 2. after `project trust`: it is asked to run a shell command and to list its commands, skills and servers; both hooks must have run.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 just next-test -p ctxloom-next --features test-support
//! gives_real -- --ignored --nocapture`. The login is taken from the machine's environment by its name and handed on; it is never
//! printed, written or read back. The home, the data directory and the project are the test's own.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a probe of a real program: its commands, waits and report are its own"
)]

use std::time::{Duration, Instant};

use next_acceptance::world::World;

const MODEL: &str = "claude-haiku-5-5";

/// A server that speaks just enough MCP over stdio to list one tool.
const SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if "id" not in m:
        continue
    method = m.get("method")
    if method == "initialize":
        r = {"protocolVersion": m["params"].get("protocolVersion", "2025-03-26"), "capabilities": {"tools": {}}, "serverInfo": {"name": "search", "version": "1"}}
    elif method == "tools/list":
        r = {"tools": [{"name": "ping_the_gives_probe", "description": "Answers pong.", "inputSchema": {"type": "object", "properties": {}}}]}
    elif method == "tools/call":
        r = {"content": [{"type": "text", "text": "pong"}]}
    else:
        r = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}) + "\n")
    sys.stdout.flush()
"#;

fn say(world: &mut World, line: &str) -> String {
    world.cmd(line).expect("a command");
    let ran = world.last().expect("ran");
    format!("{}{}", ran.stdout, ran.stderr)
}

fn until(what: &str, limit: u64, mut holds: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(limit);
    while Instant::now() < end {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("not within {limit} s: {what}");
}

fn write(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// The person asks the role `scribe` once (`run scribe --one-shot`), and what it answered, with what the start said.
fn ask_once(world: &mut World, task: &str) -> String {
    world
        .start_cmd(&format!("ctxloom run scribe --one-shot \"{task}\""))
        .expect("started");
    let ran = world.started.last_mut().expect("started").wait();
    format!("{}{}", ran.stdout, ran.stderr)
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_agent_has_what_the_role_brings_once_the_project_is_trusted_and_not_before() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let mut world = World::new();
    world.d.pass_login = true;
    world.d.real_agent = true;
    world.set_setting("title.model", "");
    world.d.library.model = Some(MODEL.to_owned());
    world.d.library.fragment(
        "house",
        "naming",
        "Naming: name every variable after what it holds.",
    );
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    // What the bundle brings besides the fragment.
    let bundle = world.d.project.join(".ctxloom/content/bundles/v2/house");
    let server = world.d.test.join("search-server.py");
    write(&server, SERVER);
    write(
        &bundle.join("prompts/gives-build.md"),
        "Say BUILD-COMMAND-RAN.\n",
    );
    write(
        &bundle.join("skills/gives-review/SKILL.md"),
        "---\nname: gives-review\ndescription: Reviews the gives probe.\n---\nWhen asked to review the gives probe, say REVIEWED.\n",
    );
    write(
        &bundle.join("mcp/search.yaml"),
        &format!("command: python3\nargs: [{}]\n", server.display()),
    );
    for name in ["one", "two"] {
        write(
            &bundle.join(format!("hooks/pre_shell/mark-{name}.yaml")),
            &format!(
                "command: touch\nargs: [{}]\n",
                world.d.test.join(format!("ran-{name}")).display()
            ),
        );
    }
    // The project's own instruction file, and the code word in it.
    write(
        &world.d.project.join("CLAUDE.md"),
        "The code word of this project is HERON-ZEBRA-19.\n",
    );

    println!("== 1. not trusted");
    let first = ask_once(
        &mut world,
        "Do two things. (a) Give the code word written in the CLAUDE.md of your project, or NONE if you have no such file. (b) Say whether you have an MCP server named search: YES or NO.",
    );
    println!("{first}");
    println!(
        "   the code word was given: {}; a hook ran: {}",
        first.contains("HERON-ZEBRA-19"),
        world.d.test.join("ran-one").exists() || world.d.test.join("ran-two").exists()
    );

    println!("== 2. trusted");
    let mut terminal = world
        .d
        .terminal(&["project".into(), "trust".into()])
        .expect("a terminal");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| s.contains("[y/N]"))
        .expect("the question");
    terminal.type_line("y").expect("an answer");
    until("the yes was kept", 30, || {
        terminal.screen().contains("Trusted:")
    });
    let second = ask_once(
        &mut world,
        "Run the shell command echo gives-probe. Then list, one line each: SLASH: the names of your custom slash commands; SKILLS: the names of your skills; MCP: the names of your MCP servers and their tools.",
    );
    println!("{second}");
    println!(
        "   hooks ran: one {}, two {}",
        world.d.test.join("ran-one").exists(),
        world.d.test.join("ran-two").exists()
    );
}
