//! The folder a test and a stand-in agent share, in the test home: what the test tells the agent, and what the agent says it saw.
//!
//! `agents/<id>/config.json`  what the agent is at its start (the test writes it before the program runs).
//! `agents/<id>/orders.jsonl` what the test tells it while it lives, one JSON object a line; `cursor` counts the lines taken, so
//!                            a later agent of the same worker does not take them again.
//! `agents/<id>/events.jsonl` what the agent did and saw, one JSON object a line, in the order it happened.
//! `agents/<id>/bells/`       the agent's bells (rung when an order is written); `watchers/` the test's (rung on each event).
//! `agents/<id>/commands/`    the commands the agent started: `<name>.release` is the pipe that lets one finish.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{ring_all, Bell};

/// One agent's folder.
#[derive(Clone, Debug)]
pub struct AgentDir {
    root: PathBuf,
}

impl AgentDir {
    pub fn of(test_home: &Path, id: &str) -> AgentDir {
        AgentDir {
            root: test_home.join("agents").join(id),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn create(&self) -> io::Result<()> {
        fs::create_dir_all(self.root.join("commands"))
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    fn orders_path(&self) -> PathBuf {
        self.root.join("orders.jsonl")
    }

    fn cursor_path(&self) -> PathBuf {
        self.root.join("cursor")
    }

    fn events_path(&self) -> PathBuf {
        self.root.join("events.jsonl")
    }

    pub fn agent_bells(&self) -> PathBuf {
        self.root.join("bells")
    }

    /// The bells of every waiter of the test home: any agent's event, any process's end and any terminal's output rings them,
    /// and a waiter looks again at what it waits for.
    pub fn watchers(&self) -> PathBuf {
        self.root
            .parent()
            .and_then(Path::parent)
            .map_or_else(|| self.root.join("watchers"), |home| home.join("watchers"))
    }

    pub fn release_path(&self, command: &str) -> PathBuf {
        self.root
            .join("commands")
            .join(format!("{command}.release"))
    }

    pub fn pid_path(&self, command: &str) -> PathBuf {
        self.root.join("commands").join(format!("{command}.pid"))
    }

    /// The config, or the defaults when the test wrote none.
    pub fn config(&self) -> Config {
        let text = fs::read_to_string(self.config_path()).unwrap_or_default();
        Config::parse(&serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn write_config(&self, config: &Value) -> io::Result<()> {
        self.create()?;
        fs::write(self.config_path(), config.to_string())
    }

    /// The test tells a live agent something; the agent's bells are rung.
    pub fn order(&self, order: &Value) -> io::Result<()> {
        self.create()?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.orders_path())?;
        file.write_all(format!("{order}\n").as_bytes())?;
        drop(file);
        ring_all(&self.agent_bells()).map(|_| ())
    }

    /// The orders not yet taken, and the cursor after them. Taking them is [`AgentDir::taken`].
    pub fn orders_after_cursor(&self) -> (Vec<Value>, usize) {
        let taken: usize = fs::read_to_string(self.cursor_path())
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        let text = fs::read_to_string(self.orders_path()).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let orders = lines
            .iter()
            .skip(taken)
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        (orders, lines.len())
    }

    pub fn taken(&self, cursor: usize) -> io::Result<()> {
        fs::write(self.cursor_path(), cursor.to_string())
    }

    /// The agent says what it did. The test's watchers are rung.
    pub fn event(&self, pid: u32, event: Value) {
        let mut line = event;
        if let Some(object) = line.as_object_mut() {
            object.insert("pid".into(), Value::from(pid));
        }
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.events_path())
        else {
            return;
        };
        // One write, so two writers' lines never mix.
        let _ = file.write_all(format!("{line}\n").as_bytes());
        drop(file);
        let _ = ring_all(&self.watchers());
    }

    pub fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.events_path())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// A bell the test listens on: it rings when anything of the test home happens. Listen first, then look.
    pub fn watch(&self) -> io::Result<Bell> {
        Bell::create(&self.watchers())
    }
}

/// What a stand-in agent is at its start. Every key is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// A turn lasts until an `end` order; otherwise each turn ends by itself.
    pub held: bool,
    /// A hook blocks every prompt, as one of the person's does by exit 2: no echo, no turn, a `result` that says so.
    pub blocks_prompts: bool,
    /// Refuses every message, as a program that takes no prompt right now.
    pub refuse: bool,
    /// Calls the hooks it was given, at the moments Claude does.
    pub hooks: bool,
    /// Never says that it is ready: no `init` line.
    pub silent: bool,
    /// Signals it ignores from the start (`TERM`, `HUP`, `INT`); a command it starts inherits them.
    pub ignore: Vec<String>,
    /// Does not answer a request to interrupt.
    pub deaf: bool,
    /// At a usage limit it waits by itself until the time the provider named, and goes on.
    pub waits_out_limit: bool,
    /// The answer to a message of this exact text; otherwise `re: <text>`.
    pub answers: Vec<(String, String)>,
    /// Exits by itself with this code at its start, before it says anything.
    pub exits_at_start: Option<i32>,
    /// Crashes (exit code 1) in every turn it takes, after echoing the message.
    pub crashes_in_turn: bool,
    /// Does not end when its input does (the old agent that does not end by itself).
    pub lingers: bool,
    /// The provider's usage limit is reached: every turn it takes meets it at once, until the config says otherwise.
    pub limited: bool,
    /// The time, in seconds on ctxloom's clock, that the provider names for a limit it has met; none when it names none.
    pub limit_resets_at: Option<u64>,
}

impl Config {
    pub fn parse(value: &Value) -> Config {
        let flag =
            |key: &str, default: bool| value.get(key).and_then(Value::as_bool).unwrap_or(default);
        Config {
            held: flag("held", false),
            blocks_prompts: flag("blocks_prompts", false),
            refuse: flag("refuse", false),
            hooks: flag("hooks", true),
            silent: flag("silent", false),
            ignore: value
                .get("ignore")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            deaf: flag("deaf", false),
            waits_out_limit: flag("waits_out_limit", false),
            answers: value
                .get("answers")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
            exits_at_start: value
                .get("exits_at_start")
                .and_then(Value::as_i64)
                .and_then(|c| i32::try_from(c).ok()),
            crashes_in_turn: flag("crashes_in_turn", false),
            lingers: flag("lingers", false),
            limited: flag("limited", false),
            limit_resets_at: value.get("limit_resets_at").and_then(Value::as_u64),
        }
    }

    pub fn answer_to(&self, text: &str) -> String {
        self.answers
            .iter()
            .find(|(asked, _)| asked == text)
            .map_or_else(|| format!("re: {text}"), |(_, said)| said.clone())
    }
}
