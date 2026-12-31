//! The stand-in agent, run as a program, on pipes and in the form of a terminal with its messaging socket.
//! Each test tells it what to do through files of a test home, and waits on its events, never on a clock.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test crate: its files and processes are the test's own"
)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use next_acceptance::agent_handle::AgentHandle;
use serde_json::{json, Value};
use test_dir::TestDir;

/// A backstop for a line that never comes; no test waits for it to pass.
const LINE_DEADLINE: Duration = Duration::from_secs(20);

struct Running {
    home: PathBuf,
    handle: AgentHandle,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    dir: Option<TestDir>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The commands it started live on without it: end each, by the number it wrote.
        let pattern = self.home.join("agents");
        for agent in std::fs::read_dir(pattern).into_iter().flatten().flatten() {
            for file in std::fs::read_dir(agent.path().join("commands"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if file.path().extension().is_some_and(|e| e == "pid") {
                    if let Some(pid) = std::fs::read_to_string(file.path())
                        .ok()
                        .and_then(|t| t.trim().parse::<i32>().ok())
                    {
                        // SAFETY: a plain signal to a command this test's agent started.
                        unsafe { libc::kill(pid, libc::SIGKILL) };
                    }
                }
            }
        }
    }
}

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_stand-in-agent")
}

/// Starts the agent on pipes, as `claude -p --input-format stream-json` is started, with `config` and `extra` arguments.
fn start(id: &str, config: &Value, extra: &[&str]) -> Running {
    start_in(
        TestDir::new("stand-in"),
        id,
        config,
        &["--session-id", "S1"],
        &[],
        extra,
    )
}

/// As [`start`], in the test home of an agent that was there before, with the program's own arguments for the conversation
/// (`--session-id S1`, or `--resume S1`) and more of its environment.
fn start_in(
    dir: TestDir,
    id: &str,
    config: &Value,
    conversation: &[&str],
    env: &[(&str, &str)],
    extra: &[&str],
) -> Running {
    let home = dir.path().to_path_buf();
    let handle = AgentHandle::new(&home, id);
    handle.configure(config).expect("config is written");
    let mut child = Command::new(exe())
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--replay-user-messages",
        ])
        .args(conversation)
        .args(extra)
        .envs(env.iter().copied())
        .env("CTXLOOM_NEXT_TEST_HOME", &home)
        .env("STAND_IN_ID", id)
        .env("CLAUDE_CONFIG_DIR", home.join("claude"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the agent starts");
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(value) = serde_json::from_str(&line) {
                if tx.send(value).is_err() {
                    return;
                }
            }
        }
    });
    Running {
        home,
        handle,
        child,
        stdin,
        lines,
        dir: Some(dir),
    }
}

impl Running {
    /// The agent is killed outright, as a crash does; its test home is what is left of it.
    fn crash(mut self) -> TestDir {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.dir.take().expect("the home is still there")
    }

    /// The lines of the conversation file of session `S1`, as the agent wrote them (the folder is claude's own, by the agent's
    /// working directory, which the test does not name).
    fn conversation(&self) -> Vec<Value> {
        let projects = self.home.join("claude/projects");
        let mut lines = Vec::new();
        for folder in std::fs::read_dir(projects).into_iter().flatten().flatten() {
            let file = folder.path().join("S1.jsonl");
            for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
                lines.push(serde_json::from_str(line).expect("a line of JSON"));
            }
        }
        lines
    }

    fn send(&mut self, line: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{line}").expect("the agent reads");
    }

    fn user(&mut self, uuid: &str, text: &str, priority: Option<&str>) {
        let mut line = json!({"type":"user","uuid":uuid,"message":{"role":"user","content":text}});
        if let Some(p) = priority {
            line["priority"] = Value::from(p);
        }
        self.send(&line);
    }

    /// The next line of stdout that `is` accepts; the others are passed over.
    fn line_where(&self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        loop {
            match self.lines.recv_timeout(LINE_DEADLINE) {
                Ok(line) if is(&line) => return line,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => panic!("no line: {what}"),
                Err(RecvTimeoutError::Disconnected) => panic!("the agent ended before: {what}"),
            }
        }
    }

    fn result(&self) -> Value {
        self.line_where("a result", |l| l["type"] == "result")
    }
}

#[test]
fn a_message_is_echoed_and_answered_in_one_turn_that_names_what_it_answered() {
    let mut agent = start("a1", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    // As Claude's stream: nothing, not even that it has started, before it is first written to.
    let init = agent.line_where("init", |l| l["subtype"] == "init");
    assert_eq!(init["session_id"], "S1");
    let echo = agent.line_where("echo", |l| l["isReplay"] == true);
    assert_eq!(echo["uuid"], "m1");
    let result = agent.result();
    assert_eq!(result["result"], "re: check the tests");
    assert_eq!(result["user_message_uuids"], json!(["m1"]));
    assert_eq!(result["is_error"], false);
}

#[test]
fn a_held_turn_lasts_until_it_is_let_go_and_says_what_it_was_told_to_write() {
    let mut agent = start("a2", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent
        .handle
        .wait_for("turn-begun", 1)
        .expect("the turn begins");
    agent.handle.write("two of the tests").expect("order");
    let seen = agent.line_where("the text", |l| {
        l["event"]["delta"]["text"] == "two of the tests"
    });
    assert_eq!(seen["type"], "stream_event");
    assert!(
        agent.handle.events_of("turn-ended").is_empty(),
        "held: the turn has not ended"
    );
    agent.handle.end_turn().expect("order");
    assert_eq!(agent.result()["result"], "two of the tests");
}

#[test]
fn an_interrupt_cuts_a_turn_and_the_message_that_waited_begins_the_next() {
    let mut agent = start("a3", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent.user("m2", "now the docs", Some("later"));
    agent.send(
        &json!({"type":"control_request","request_id":"r1","request":{"subtype":"interrupt"}}),
    );
    let answered = agent.line_where("the answer", |l| l["type"] == "control_response");
    assert_eq!(answered["response"]["request_id"], "r1");
    assert_eq!(agent.result()["terminal_reason"], "aborted_streaming");
    // The queued message begins its turn.
    agent
        .handle
        .wait_for("turn-begun", 2)
        .expect("the next turn begins");
    assert_eq!(
        agent.handle.events_of("turn-begun")[1]["texts"],
        json!(["now the docs"])
    );
}

#[test]
fn an_agent_that_does_not_hear_an_interrupt_goes_on() {
    let mut agent = start("a4", &json!({"held": true, "deaf": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent.send(
        &json!({"type":"control_request","request_id":"r1","request":{"subtype":"interrupt"}}),
    );
    agent
        .handle
        .wait_for("interrupt-ignored", 1)
        .expect("heard and ignored");
    assert!(agent.handle.events_of("turn-ended").is_empty());
}

#[test]
fn a_refused_message_begins_no_turn_and_says_so() {
    let mut agent = start("a5", &json!({"refuse": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("refused", 1).expect("refused");
    assert!(agent.handle.events_of("turn-begun").is_empty());
    assert_eq!(
        agent.line_where("refusal", |l| l["subtype"] == "message_refused")["uuid"],
        "m1"
    );
    // Taking messages again.
    agent
        .handle
        .order(&json!({"op":"refuse","on":false}))
        .expect("order");
    agent
        .handle
        .wait_for("refusing", 1)
        .expect("the order was taken");
    agent.user("m2", "now the docs", None);
    assert_eq!(agent.result()["user_message_uuids"], json!(["m2"]));
}

#[test]
fn the_order_of_urgency_in_a_turn_is_claudes_a_steer_joins_and_an_urgent_one_ends_it_after_the_tool(
) {
    let mut agent = start("a6", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"command","name":"build","tool":true}))
        .expect("order");
    agent
        .handle
        .wait_for("command-started", 1)
        .expect("running");
    agent.user("m2", "and the docs", Some("next"));
    agent.user("m3", "stop there", Some("now"));
    agent
        .handle
        .wait_for("received", 3)
        .expect("all three arrived");
    assert!(
        agent.handle.events_of("joined").is_empty(),
        "a steer waits for the tool"
    );
    agent.handle.release_command("build").expect("let finish");
    agent.handle.wait_for("command-ended", 1).expect("ended");
    let result = agent.result();
    assert_eq!(result["user_message_uuids"], json!(["m1", "m2"]));
    // The urgent message is the next turn.
    agent.handle.wait_for("turn-begun", 2).expect("next");
    assert_eq!(
        agent.handle.events_of("turn-begun")[1]["texts"],
        json!(["stop there"])
    );
}

#[test]
fn an_interrupt_in_a_tool_kills_its_command_and_says_the_tools_were_cut() {
    let mut agent = start("a7", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"command","name":"build","tool":true}))
        .expect("order");
    agent
        .handle
        .wait_for("command-started", 1)
        .expect("running");
    let pid = agent.handle.command_pid("build").expect("pid");
    agent.send(
        &json!({"type":"control_request","request_id":"r1","request":{"subtype":"interrupt"}}),
    );
    assert_eq!(agent.result()["terminal_reason"], "aborted_tools");
    agent
        .handle
        .wait_for("command-ended", 1)
        .expect("the command ended");
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists() || is_zombie(pid));
}

fn is_zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z"))
}

#[test]
fn a_command_lives_on_after_its_agent_is_killed() {
    let mut agent = start("a8", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"command","name":"watch"}))
        .expect("order");
    agent
        .handle
        .wait_for("command-started", 1)
        .expect("running");
    let pid = agent.handle.command_pid("watch").expect("pid");
    agent
        .handle
        .order(&json!({"op":"signal","signal":"KILL"}))
        .expect("order");
    let status = agent.child.wait().expect("ended");
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        status.signal(),
        Some(9),
        "ended by the signal, said as it was"
    );
    assert!(
        std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "the command lives on"
    );
    agent.handle.release_command("watch").expect("let finish");
}

#[test]
fn an_agent_exits_by_the_code_it_is_given_and_a_command_ignoring_the_hangup_inherits_it() {
    let mut agent = start("a9", &json!({"held": true, "ignore": ["HUP"]}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"command","name":"watch"}))
        .expect("order");
    agent
        .handle
        .wait_for("command-started", 1)
        .expect("running");
    let pid = agent.handle.command_pid("watch").expect("pid");
    let ignored = std::fs::read_to_string(format!("/proc/{pid}/status")).expect("status");
    let sig_ign = ignored
        .lines()
        .find(|l| l.starts_with("SigIgn:"))
        .expect("SigIgn")
        .to_string();
    let mask = u64::from_str_radix(sig_ign.trim_start_matches("SigIgn:").trim(), 16).expect("hex");
    assert_ne!(
        mask & (1 << 0),
        0,
        "SIGHUP is bit 1: ignored by the command too"
    );
    agent
        .handle
        .order(&json!({"op":"exit","code":3}))
        .expect("order");
    assert_eq!(agent.child.wait().expect("ended").code(), Some(3));
    agent.handle.release_command("watch").expect("let finish");
}

#[test]
fn the_agents_process_file_names_it_by_number_and_start() {
    let mut agent = start("a10", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("ready", 1).expect("ready");
    let pid = agent.child.id();
    let file = agent
        .home
        .join("claude/sessions")
        .join(format!("{pid}.json"));
    let doc: Value =
        serde_json::from_str(&std::fs::read_to_string(file).expect("the file")).expect("json");
    assert_eq!(doc["pid"], pid);
    assert_eq!(doc["procStart"], next_acceptance::stand_in::proc_start(pid));
    assert_eq!(doc["sessionId"], "S1");
}

#[test]
fn hooks_it_was_given_are_called_at_the_moments_claude_calls_them() {
    let home = TestDir::new("hooks-settings");
    let log = home.path().join("hooks.log");
    let settings = home.path().join("settings.json");
    let hook = |event: &str| {
        json!({event: [{"hooks": [{"type":"command",
            "command": format!("cat >> {}; echo >> {}; echo '{{\"additionalContext\":\"from {event}\"}}'", log.display(), log.display())}]}]})
    };
    let mut hooks = serde_json::Map::new();
    for event in ["SessionStart", "UserPromptSubmit", "Stop"] {
        hooks.extend(hook(event).as_object().expect("object").clone());
    }
    std::fs::write(&settings, json!({"hooks": hooks}).to_string()).expect("settings");
    let mut agent = start(
        "a11",
        &json!({}),
        &["--settings", settings.to_str().expect("utf8")],
    );
    agent.user("m1", "check the tests", None);
    agent.result();
    agent
        .handle
        .wait(" stop", |e| e.iter().any(|x| x["event"] == "Stop"))
        .expect("stop hook");
    let seen: Vec<String> = agent
        .handle
        .events_of("hook")
        .iter()
        .map(|e| e["event"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(seen, ["SessionStart", "UserPromptSubmit", "Stop"]);
    let log = std::fs::read_to_string(log).expect("log");
    assert!(
        log.contains("\"hook_event_name\":\"UserPromptSubmit\"")
            && log.contains("\"prompt\":\"check the tests\"")
    );
    assert!(agent
        .handle
        .events_of("given")
        .iter()
        .any(|g| g["text"] == "from UserPromptSubmit"));
}

/// As the real program does (measured, Claude Code, Haiku): a prompt that a `UserPromptSubmit` hook blocks (exit 2) is not echoed, is not in
/// the conversation, starts no turn, and ends in a `result` that is no error and names no message.
#[test]
fn a_prompt_that_a_hook_blocks_gets_a_result_and_no_echo() {
    let home = TestDir::new("hooks-block");
    let settings = home.path().join("settings.json");
    std::fs::write(
        &settings,
        json!({"hooks": {"UserPromptSubmit": [{"hooks": [{"type":"command","command":"exit 2"}]}]}})
            .to_string(),
    )
    .expect("settings");
    let mut agent = start(
        "a12",
        &json!({}),
        &["--settings", settings.to_str().expect("utf8")],
    );
    agent.user("m1", "check the tests", None);
    let result = agent.result();
    assert_eq!(result["is_error"], false);
    assert!(
        result["result"]
            .as_str()
            .unwrap_or("")
            .contains("blocked by hook"),
        "{result}"
    );
    assert!(result.get("user_message_uuids").is_none(), "{result}");
    assert!(agent.handle.events_of("turn-begun").is_empty());
}

#[test]
fn the_mcp_server_it_was_given_is_called_in_claudes_order() {
    let home = TestDir::new("mcp");
    let server = home.path().join("server.sh");
    // Answers each line by its id, as a server does, and the tool call with the arguments it got.
    std::fs::write(&server, r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *server/discover*) printf '{"jsonrpc":"2.0","id":"server-discover-probe-1","error":{"code":-32601,"message":"no"}}\n' ;;
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{},"serverInfo":{"name":"s","version":"1"}}}\n' ;;
    *tools/call*) printf '{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"got: %s"}]}}\n' "$(printf '%s' "$line" | sed 's/.*"arguments"://; s/}$//' | tr -d '"')" ;;
  esac
done
"#).expect("script");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let config = home.path().join("mcp.json");
    std::fs::write(
        &config,
        json!({"mcpServers":{"ctxloom":{"command":server,"args":[]}}}).to_string(),
    )
    .expect("config");
    let agent = start(
        "a12",
        &json!({"held": true}),
        &["--mcp-config", config.to_str().expect("utf8")],
    );
    agent.handle.order(&json!({"op":"mcp","server":"ctxloom","tool":"worker_list","args":{"all":true},"label":"l1"})).expect("order");
    let events = agent.handle.wait_for("mcp-answered", 1).expect("answered");
    let answered = events
        .iter()
        .find(|e| e["ev"] == "mcp-answered")
        .expect("event");
    assert_eq!(answered["label"], "l1");
    assert!(
        answered["text"].as_str().unwrap_or("").contains("all:true"),
        "{answered}"
    );
}

#[test]
fn a_usage_limit_ends_a_turn_with_the_providers_refusal_unless_the_program_waits_it_out() {
    let mut agent = start("a13", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"limit","resets_at":1_800_000_000}))
        .expect("order");
    let limit = agent.line_where("limit", |l| l["type"] == "rate_limit_event");
    assert_eq!(limit["rate_limit_info"]["resetsAt"], 1_800_000_000_u64);
    let result = agent.result();
    assert_eq!(
        (
            result["is_error"].clone(),
            result["api_error_status"].clone()
        ),
        (json!(true), json!(429))
    );
}

#[test]
fn a_program_that_waits_out_its_limit_goes_on_when_the_shared_clock_reaches_the_time() {
    use worker_ports::Clock;
    let mut agent = start("a14", &json!({"held": true, "waits_out_limit": true}), &[]);
    let clock = worker_test_support::SharedClock::open(&agent.home).expect("clock");
    let resets = clock.now().since_epoch().as_secs() + 3600;
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"limit","resets_at":resets}))
        .expect("order");
    agent.handle.wait_for("limit-reached", 1).expect("reached");
    clock
        .wait_for_sleepers(1)
        .expect("the agent sleeps on the clock");
    assert!(agent.handle.events_of("limit-lifted").is_empty());
    clock.advance(Duration::from_secs(3600)).expect("moves");
    agent.handle.wait_for("limit-lifted", 1).expect("lifted");
    assert_eq!(agent.result()["is_error"], false);
}

#[test]
fn a_clear_begins_a_new_conversation_as_recorded() {
    let mut agent = start("a15", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    agent.result();
    agent.send(&json!({"type":"user","message":{"role":"user","content":"/clear"}}));
    let reset = agent.line_where("reset", |l| l["type"] == "conversation_reset");
    assert_eq!(reset["trigger"], "clear");
    let init = agent.line_where("init", |l| l["subtype"] == "init");
    assert_ne!(init["session_id"], "S1");
}

#[test]
fn the_end_of_stdin_ends_the_agent_after_its_turn() {
    let mut agent = start("a16", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    agent.result();
    drop(agent.stdin.take());
    assert_eq!(agent.child.wait().expect("ended").code(), Some(0));
}

// --- the terminal form ---------------------------------------------------------------------------------------------

fn start_terminal(id: &str, config: &Value) -> (Running, UnixStream) {
    let dir = TestDir::new("stand-in-terminal");
    let home = dir.path().to_path_buf();
    let handle = AgentHandle::new(&home, id);
    handle.configure(config).expect("config");
    let socket = home.join("claude.sock");
    let mut child = Command::new(exe())
        .args(["--messaging-socket-path", socket.to_str().expect("utf8")])
        .env("CTXLOOM_NEXT_TEST_HOME", &home)
        .env("STAND_IN_ID", id)
        .env("CLAUDE_CONFIG_DIR", home.join("claude"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts");
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(json!(line));
        }
    });
    let running = Running {
        home,
        handle,
        child,
        stdin,
        lines,
        dir: Some(dir),
    };
    running.handle.wait_for("ready", 1).expect("ready");
    let stream = UnixStream::connect(&socket).expect("the socket is listening");
    (running, stream)
}

fn post(stream: &mut UnixStream, text: &str, priority: &str) {
    let auth = json!({"type":"auth","token":"t"});
    let user = json!({"type":"user","message":{"role":"user","content":text},"priority":priority});
    write!(stream, "{auth}\n{user}\n").expect("the post is written");
}

#[test]
fn a_post_to_the_messaging_socket_starts_a_turn_in_an_idle_terminal_agent() {
    let (agent, mut stream) = start_terminal("t1", &json!({}));
    post(&mut stream, "check the tests", "later");
    agent.handle.wait_for("turn-ended", 1).expect("answered");
    assert_eq!(
        agent.handle.events_of("received")[0]["text"],
        "check the tests"
    );
    let shown = agent.line_where("the answer on the screen", |l| l == "re: check the tests");
    assert_eq!(shown, "re: check the tests");
}

#[test]
fn a_terminal_agent_refuses_a_post_by_saying_so_on_the_socket() {
    let (agent, mut stream) = start_terminal("t2", &json!({"refuse": true}));
    post(&mut stream, "check the tests", "later");
    agent.handle.wait_for("refused", 1).expect("refused");
    let mut reply = String::new();
    BufReader::new(&stream)
        .read_line(&mut reply)
        .expect("a reply");
    assert!(reply.contains("busy"), "{reply}");
}

#[test]
fn what_a_person_types_is_a_message_and_a_question_on_the_screen_is_answered_by_typing() {
    let (mut agent, _stream) = start_terminal("t3", &json!({"held": true}));
    writeln!(agent.stdin.as_mut().expect("stdin"), "check the tests").expect("typed");
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent
        .handle
        .order(&json!({"op":"ask_on_screen","tool":"Bash","input":{"command":"rm -rf build/"}}))
        .expect("order");
    agent.handle.wait_for("screen-ask", 1).expect("asks");
    let on_screen = agent.line_where("the question", |l| {
        l.as_str().is_some_and(|s| s.contains("rm -rf build/"))
    });
    assert!(on_screen.as_str().unwrap_or("").contains("[y/n]"));
    writeln!(agent.stdin.as_mut().expect("stdin"), "y").expect("typed");
    let events = agent.handle.wait_for("tool-ran", 1).expect("ran");
    assert!(events
        .iter()
        .any(|e| e["ev"] == "screen-ask-answered" && e["allowed"] == true));
}

#[test]
fn a_terminal_agent_that_is_hung_up_on_goes_on_when_it_ignores_the_signal() {
    let (agent, _stream) = start_terminal("t4", &json!({"ignore": ["HUP"]}));
    // SAFETY: a signal to the process this test started.
    unsafe { libc::kill(i32::try_from(agent.child.id()).expect("pid"), libc::SIGHUP) };
    // Still there: it answers an order after the signal.
    agent
        .handle
        .order(&json!({"op":"write","text":"still here"}))
        .expect("order");
    agent.handle.wait_for("wrote", 1).expect("it went on");
}

// ---- the conversation file, and going on with a turn that was cut ----

const GO_ON: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";

fn user_ids(lines: &[Value]) -> Vec<String> {
    lines
        .iter()
        .filter(|l| l["type"] == "user")
        .filter_map(|l| l["uuid"].as_str().map(str::to_owned))
        .collect()
}

fn ended_turn(lines: &[Value]) -> bool {
    lines
        .iter()
        .rfind(|l| l["type"] == "user" || l["type"] == "assistant")
        .is_some_and(|l| l["type"] == "assistant" && l["message"]["stop_reason"] == "end_turn")
}

/// The file holds a message when the agent has taken it, and a turn is over when the agent wrote its end; a message that waits in
/// the agent's queue is in the file only when a turn takes it.
#[test]
fn the_conversation_file_holds_what_the_agent_took_and_the_end_of_each_turn() {
    let mut agent = start("c1", &json!({"held": true}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("turn-begun", 1).expect("begins");
    agent.user("m2", "now the docs", Some("later"));
    agent.send(
        &json!({"type":"control_request","request_id":"r1","request":{"subtype":"interrupt"}}),
    );
    agent.result();
    agent
        .handle
        .wait_for("turn-begun", 2)
        .expect("the next turn begins");
    let lines = agent.conversation();
    assert_eq!(user_ids(&lines), ["m1", "m2"]);
    assert!(!ended_turn(&lines), "the second turn is held: {lines:?}");
    // What waited in the queue was not in the file while it waited: the interrupted turn's file has only m1 before m2 began.
    let order: Vec<&str> = lines.iter().filter_map(|l| l["uuid"].as_str()).collect();
    assert_eq!(order, ["m1", "m2"]);
}

#[test]
fn a_turn_that_ends_is_ended_in_the_file() {
    let mut agent = start("c2", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    agent.result();
    let lines = agent.conversation();
    assert_eq!(user_ids(&lines), ["m1"]);
    assert!(ended_turn(&lines));
}

/// Resumed, an agent that finds a turn cut goes on with it only when its launch says so; a conversation whose last turn ended has
/// nothing to go on with, whatever the launch says.
#[test]
fn a_resumed_agent_goes_on_with_a_cut_turn_when_told_by_its_environment_and_not_otherwise() {
    for (env, goes_on) in [
        (&[(GO_ON, "1")][..], true),
        (&[][..], false),
        (&[(GO_ON, "0")][..], false),
    ] {
        let mut first = start("c3", &json!({"held": true}), &[]);
        first.user("m1", "check the tests", None);
        first.handle.wait_for("turn-begun", 1).expect("begins");
        // A turn that is said to have begun is in the conversation: whoever kills the agent then finds a cut turn.
        assert!(
            !first.conversation().is_empty(),
            "the turn's message is written before the turn is told"
        );
        let dir = first.crash();
        let mut second = start_in(dir, "c3", &json!({}), &["--resume", "S1"], env, &[]);
        if goes_on {
            second.line_where("init", |l| l["subtype"] == "init");
            let result = second.result();
            assert_eq!(result["result"], "re: check the tests");
            assert_eq!(
                result["user_message_uuids"],
                json!(["m1"]),
                "the result of a turn it took up names the messages that were cut with it"
            );
            let went = second.handle.events_of("turn-continued");
            assert_eq!(went[0]["texts"], json!(["check the tests"]));
            assert!(ended_turn(&second.conversation()));
        } else {
            second
                .handle
                .wait_for("cut-turn-left", 1)
                .expect("it says that it waits");
            assert!(
                second.handle.events_of("turn-continued").is_empty(),
                "{env:?}"
            );
            // It waits for a word, and answers the next message only.
            second.user("m2", "now the docs", None);
            second.line_where("init", |l| l["subtype"] == "init");
            assert_eq!(second.result()["result"], "re: now the docs");
        }
    }
}

#[test]
fn a_resumed_agent_whose_last_turn_ended_goes_on_with_nothing() {
    let mut first = start("c4", &json!({}), &[]);
    first.user("m1", "check the tests", None);
    first.result();
    let dir = first.crash();
    let mut second = start_in(
        dir,
        "c4",
        &json!({}),
        &["--resume", "S1"],
        &[(GO_ON, "1")],
        &[],
    );
    second.user("m2", "now the docs", None);
    second.line_where("init", |l| l["subtype"] == "init");
    assert_eq!(second.result()["result"], "re: now the docs");
    assert!(second.handle.events_of("turn-continued").is_empty());
}

#[test]
fn the_agent_leaves_a_key_file_beside_its_process_file_as_the_real_one_does() {
    let mut agent = start("a10k", &json!({}), &[]);
    agent.user("m1", "check the tests", None);
    agent.handle.wait_for("ready", 1).expect("ready");
    let pid = agent.child.id();
    let name = format!("{pid}.{:0>64x}.key", pid);
    let text = std::fs::read_to_string(agent.home.join("claude/sessions").join(name))
        .expect("the key file");
    assert!(text.starts_with("test-"), "{text}");
}
