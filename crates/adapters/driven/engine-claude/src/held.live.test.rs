//! The measurements of `held.rs` against the real Claude Code, to be repeated for each new version of it: a message is in the
//! conversation file exactly when the resumed agent knows it, a cut turn is gone on with only when the launch says so, and a
//! message sent into a running turn is held only once Claude has taken it. Never part of a gate: the tests are `#[ignore]`d, and
//! even asked for (`cargo nextest run --run-ignored all`, or `just test-pkg engine-claude` with `--run-ignored all`) they do
//! nothing unless `CTXLOOM_LIVE_CLAUDE=1` is set and a login is in `CLAUDE_CODE_OAUTH_TOKEN` (or
//! `CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN`). Every run is in a throwaway home with the cheapest model, and ended by the test;
//! the login is passed on by the environment and never printed.
//!
//! How it was run: the `#[ignore]` lines were taken off for one run, and `CTXLOOM_LIVE_CLAUDE=1 just test-pkg engine-claude` made
//! (the gates cannot pass `--run-ignored`); then they were put back.
//!
//! Measured on claude 2.1.358 (Linux, Haiku), each case alone: killed 100 ms after the write, the message is not held; after the
//! echo it is, and the cut turn is finished by the resumed agent with the variable and waited out without it; a finished turn is
//! held and over; two sends merged into one line are both held, and one that waited in claude's queue is not held until claude
//! takes it.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "live test: it starts the real program, in a home and a folder of its own, and reads its files"
)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use engine_ports::Holding;
use file_system::{Os, Rooted};
use serde_json::{json, Value};

use crate::held::{conversation_holds, RESUME_CUT_TURN};

const MODEL: &str = "claude-haiku-5-5";
const LINE: Duration = Duration::from_secs(90);
/// How long the resumed agent is given to do something it was not told to: the measurement waits for nothing to happen.
const QUIET: Duration = Duration::from_secs(15);

fn token() -> Option<String> {
    [
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN",
    ]
    .iter()
    .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
}

fn live() -> bool {
    std::env::var("CTXLOOM_LIVE_CLAUDE").is_ok_and(|v| v == "1") && token().is_some()
}

fn uuid(n: u32) -> String {
    format!(
        "{n:08x}-0000-4000-8000-{:012x}",
        u64::from(std::process::id())
    )
}

struct Agent {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Value>,
}

impl Agent {
    fn say(&mut self, id: &str, text: &str, priority: Option<&str>) {
        let mut line = json!({"type":"user","uuid":id,"message":{"role":"user","content":text}});
        if let Some(priority) = priority {
            line["priority"] = json!(priority);
        }
        writeln!(self.stdin, "{line}").expect("claude reads its input");
    }

    /// The next line that `is` accepts, within `within`.
    fn until(&self, within: Duration, is: impl Fn(&Value) -> bool) -> Option<Value> {
        loop {
            match self.lines.recv_timeout(within) {
                Ok(line) if is(&line) => return Some(line),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Place {
    root: Rooted,
    work: PathBuf,
    session: String,
}

impl Place {
    fn new() -> Place {
        let root = Rooted::temp().expect("a throwaway folder");
        let work = root.root().join("work");
        std::fs::create_dir_all(&work).expect("a working folder");
        Place {
            root,
            work,
            session: uuid(0),
        }
    }

    fn home(&self) -> PathBuf {
        self.root.root().join("home")
    }

    fn start(&self, resume: bool, env: &[(&str, &str)]) -> Agent {
        let mut command = Command::new("claude");
        command
            .args([
                "-p",
                "--model",
                MODEL,
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--replay-user-messages",
                "--strict-mcp-config",
                "--tools",
                "Bash",
                "--allowedTools",
                "Bash",
                if resume { "--resume" } else { "--session-id" },
                &self.session,
            ])
            .current_dir(&self.work)
            .env_clear()
            .env("HOME", self.root.root())
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("CLAUDE_CONFIG_DIR", self.home())
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_OAUTH_TOKEN", token().unwrap_or_default())
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().expect("claude starts");
        let stdin = child.stdin.take().expect("stdin");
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
        Agent {
            child,
            stdin,
            lines,
        }
    }

    fn holds(&self, ids: &[String]) -> engine_ports::Looked {
        let fs = Os::new(os::host(), Path::new("/")).expect("the file system");
        conversation_holds(
            &fs,
            &self.home(),
            &self.work.display().to_string(),
            &self.session,
            ids,
            &[],
            &|_| Vec::new(),
        )
    }
}

const TOOL_TURN: &str =
    "Run the command `sleep 6` with Bash. When it has ended, reply with exactly the word PELICAN.";

fn is_result(line: &Value) -> bool {
    line["type"] == "result"
}

fn calls_a_tool(line: &Value) -> bool {
    line["type"] == "assistant" && line.to_string().contains("\"tool_use\"")
}

/// A message is held when claude wrote it, and not when it was killed first.
#[test]
#[ignore = "network: the real Claude Code, with CTXLOOM_LIVE_CLAUDE=1 and a login in the environment"]
fn test_live_a_message_is_held_exactly_when_the_agent_took_it() {
    if !live() {
        return;
    }
    let ids = vec![uuid(1)];
    // Killed at once: the write may not have reached the file.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    agent.say(&ids[0], "Reply only with the word ONE.", None);
    agent.kill();
    assert_ne!(
        place.holds(&ids).holding,
        [Holding::Holds],
        "killed with the write in flight"
    );
    // After the echo it is held, and the turn that was cut has not ended.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    agent.say(&ids[0], TOOL_TURN, None);
    assert!(
        agent.until(LINE, calls_a_tool).is_some(),
        "claude calls the tool"
    );
    agent.kill();
    let looked = place.holds(&ids);
    assert_eq!(looked.holding, [Holding::Holds]);
    assert!(!looked.turn_over, "the turn was cut in its tool");
    // A finished turn is held, and over.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    agent.say(&ids[0], "Reply only with the word ONE.", None);
    assert!(agent.until(LINE, is_result).is_some());
    agent.kill();
    let looked = place.holds(&ids);
    assert_eq!(looked.holding, [Holding::Holds]);
    assert!(looked.turn_over);
    assert!(
        looked.answer.as_deref().is_some_and(|a| a.contains("ONE")),
        "the words of the turn that ended: {:?}",
        looked.answer
    );
}

/// The resumed agent goes on with the cut turn exactly when the launch says so.
#[test]
#[ignore = "network: the real Claude Code, with CTXLOOM_LIVE_CLAUDE=1 and a login in the environment"]
fn test_live_a_cut_turn_is_gone_on_with_only_when_the_launch_says_so() {
    if !live() {
        return;
    }
    for goes_on in [true, false] {
        let place = Place::new();
        let mut agent = place.start(false, &[]);
        agent.say(&uuid(1), TOOL_TURN, None);
        assert!(agent.until(LINE, calls_a_tool).is_some());
        agent.kill();
        let env: &[(&str, &str)] = if goes_on {
            &[(RESUME_CUT_TURN, "1")]
        } else {
            &[]
        };
        let agent = place.start(true, env);
        let result = agent.until(if goes_on { LINE } else { QUIET }, is_result);
        assert_eq!(
            result.is_some(),
            goes_on,
            "the resumed agent {} its cut turn",
            if goes_on { "finishes" } else { "leaves" }
        );
        if let Some(result) = result {
            assert!(
                result["result"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("PELICAN"),
                "{result}"
            );
            // What claude says of the turn it took up by itself: whether it names a message of ours.
            eprintln!(
                "user_message_uuids of the continued turn: {}",
                result
                    .get("user_message_uuids")
                    .map_or_else(|| "absent".to_owned(), ToString::to_string)
            );
        }
        agent.kill();
    }
}

/// A message sent into a running turn is held when claude has taken it, not while it waits; sends that claude joined into one line
/// are all held.
#[test]
#[ignore = "network: the real Claude Code, with CTXLOOM_LIVE_CLAUDE=1 and a login in the environment"]
fn test_live_a_message_that_waits_is_not_held_and_one_that_was_taken_or_merged_is() {
    if !live() {
        return;
    }
    let ids: Vec<String> = (1..=4).map(uuid).collect();
    // Sent into a tool that runs, and the agent killed before it took them: not held.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    agent.say(&ids[0], TOOL_TURN, None);
    assert!(agent.until(LINE, calls_a_tool).is_some());
    agent.say(&ids[1], "Say A", None);
    agent.kill();
    let looked = place.holds(&ids[..2]);
    assert_eq!(looked.holding, [Holding::Holds, Holding::Lacks]);
    // Taken by claude after the tool: held, whether it started a turn or joined the running one.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    agent.say(&ids[0], TOOL_TURN, None);
    assert!(agent.until(LINE, calls_a_tool).is_some());
    agent.say(&ids[1], "Say A", None);
    agent.say(&ids[2], "Say B", None);
    assert!(agent.until(LINE, is_result).is_some());
    agent.kill();
    assert_eq!(place.holds(&ids[..3]).holding, [Holding::Holds; 3]);
    // Sent together to an idle agent: merged into one line, and every one of them held.
    let place = Place::new();
    let mut agent = place.start(false, &[]);
    for (id, text) in ids.iter().zip(["Say A", "Say B", "Say C", "Say D"]) {
        agent.say(id, text, None);
    }
    assert!(agent.until(LINE, is_result).is_some());
    assert!(
        agent.until(LINE, is_result).is_some()
            || place
                .holds(&ids)
                .holding
                .iter()
                .all(|h| *h == Holding::Holds)
    );
    agent.kill();
    assert_eq!(place.holds(&ids).holding, [Holding::Holds; 4]);
}
