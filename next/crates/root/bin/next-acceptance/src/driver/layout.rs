//! Where the program under test keeps what a test sets, and what it is called. A role is written under `agents:` of the person's own
//! library (`library_fixture::write_roles`), as a person writes one. One place, so the program's owner changes a line here and no step.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

/// The program's name in a command line of a scenario (`ctxloom ...` runs this).
pub const PROGRAM: &str = "ctxloom-next";

/// The settings file of the home: `<data>/config.json`, the keys and shapes of `worker-config`, which reads it.
pub fn settings_file(data: &Path) -> PathBuf {
    data.join("config.json")
}

/// A role as the test writes it. Only what a scenario sets is a field.
#[derive(Clone, Debug)]
pub struct RoleSpec {
    pub name: String,
    /// The program that is the agent. `None`: a path that is not there (the scenario "the program that a child runs cannot be found").
    pub program: Option<PathBuf>,
    pub model: String,
    /// The effort that the role gives its program, when it gives one.
    pub effort: Option<String>,
    /// Texts the role loads; each is a guidance fragment.
    pub guidance: Vec<String>,
    pub container: bool,
    /// The role says nothing of where its agent runs.
    pub no_place: bool,
    pub prompts_off: bool,
    /// The program's own permission words (`permissions` of its settings), when the role sets some.
    pub permissions: Option<Value>,
    pub default: bool,
    /// The role's `env:` entries: a variable and the template that fills it.
    pub env: Vec<(String, String)>,
}

impl RoleSpec {
    pub fn new(name: &str, program: &Path) -> RoleSpec {
        RoleSpec {
            name: name.into(),
            program: Some(program.to_owned()),
            model: format!("model-of-{name}"),
            effort: None,
            guidance: Vec::new(),
            container: false,
            no_place: false,
            prompts_off: false,
            permissions: None,
            default: false,
            env: Vec::new(),
        }
    }

    /// What the role says of the program's own settings: the permissions it was given, or the mode that leaves its prompts off.
    pub fn settings(&self) -> Value {
        if self.prompts_off {
            json!({"defaultMode": "bypassPermissions"})
        } else {
            // `[inferred]` The permissions document as the adapter writes it into the home: the permissions themselves (`allow`, `deny`),
            // not a settings file that holds them; the mode that leaves the prompts off is the same text's `defaultMode`.
            self.permissions.clone().unwrap_or(Value::Null)
        }
    }

    /// The role's entry under `agents:`: its engine, the place it runs, its model and its permissions. What `agents:` cannot say is not
    /// written: the program (`claude`, found by the path of the test home).
    pub fn agents_entry(&self) -> String {
        let mut entry = format!("  {}:\n    engine: claude-code\n", self.name);
        let profiles = if self.guidance.is_empty() {
            "[]".to_owned()
        } else {
            format!("[{}]", self.name)
        };
        entry.push_str(&format!("    profiles: {profiles}\n"));
        if !self.env.is_empty() {
            entry.push_str("    env:\n");
            for (variable, template) in &self.env {
                entry.push_str(&format!("      {variable}: \"{template}\"\n"));
            }
        }
        if self.container {
            entry.push_str("    runtime:\n      use: container-rootless\n");
        } else if !self.no_place {
            entry.push_str("    runtime: host\n");
        }
        entry.push_str(&format!(
            "    engines:\n      claude-code:\n        model: {}\n",
            self.model
        ));
        if let Some(effort) = &self.effort {
            entry.push_str(&format!("        effort: {effort}\n"));
        }
        let permissions = self.settings();
        if !permissions.is_null() {
            entry.push_str(&format!("        permissions: {permissions}\n"));
        }
        entry
    }
}

/// The times a scenario names, each by the words of the scenario and the key it is set under: the names are `worker-config`'s, which
/// reads the file, and nowhere written again.
pub const TIMES: [(&str, &str); 4] = [
    (
        "the time that an ask waits for an answer",
        worker_config::ASK_WAIT,
    ),
    (
        "the time after which a child that keeps crashing is given up",
        worker_config::GIVE_UP_AFTER,
    ),
    (
        "the longest wait before a new start",
        worker_config::LONGEST_WAIT,
    ),
    (
        "the time that an agent and its runner have to react to a stop",
        worker_config::STOP_WAIT,
    ),
];

/// The setting that lets a role with its prompts off run on the host.
pub const PROMPTS_OFF_ON_HOST: &str = worker_config::ALLOW_PROMPTS_OFF_ON_HOST;

/// What the file holds for a setting the test set: a time (kept as seconds) as text in the way ctxloom writes one, the flag as a flag.
pub fn setting_json(key: &str, value: &str) -> Value {
    if key == PROMPTS_OFF_ON_HOST {
        Value::Bool(value == "true")
    } else if key == worker_config::TITLE_MODEL {
        Value::String(value.to_owned())
    } else if key == worker_config::CONTAINER_MEMORY {
        // A size in bytes, as the file holds it: a number.
        value.parse::<u64>().map_or(Value::Null, Value::from)
    } else if [
        worker_config::COMPANIONS_LEFT_OUT,
        worker_config::LEAVE_OUT_BY_ROLE,
    ]
    .contains(&key)
    {
        // A table by role, as the file holds it: written in the scenario as JSON.
        serde_json::from_str(value).unwrap_or(Value::Null)
    } else {
        Value::String(format!("{value}s"))
    }
}

pub fn time_key(words: &str) -> Option<&'static str> {
    TIMES.iter().find(|(w, _)| *w == words).map(|(_, k)| *k)
}

/// "2 minutes", "1 hour", "90 minutes", "2 days", "30 days", "20 seconds": a time as the scenarios write it.
pub fn parse_duration(text: &str) -> Option<Duration> {
    let mut parts = text.split_whitespace();
    let n: u64 = parts.next()?.parse().ok()?;
    let unit = parts.next()?.trim_end_matches('s');
    let seconds = match unit {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        "day" => 86_400,
        _ => return None,
    };
    Some(Duration::from_secs(n * seconds))
}

/// The moments of the program, by name: where a scenario holds or kills a process. `[inferred]` (A7 and the daemon's units take
/// these names or say theirs). A moment of one worker's runner has the worker's name in it, so two workers do not meet at one.
pub mod moments {
    /// The runner has decided to hand a message over and has not written it.
    pub fn handover_before_write() -> String {
        "hand-over-before-write".to_owned()
    }
    /// The runner has recorded that it will hand a message over, and has not handed it.
    pub fn handover_recorded(worker: &str) -> String {
        format!("runner-{worker}-handover-recorded")
    }
    /// The runner has handed the message to its agent, and has recorded nothing more.
    pub fn handover_made(worker: &str) -> String {
        format!("runner-{worker}-handover-made")
    }
    /// The runner is about to give its agent the guidance, the message or a hook's answer; `what` is `guidance`, `message`, `hook-answer`.
    pub fn agent_receives(worker: &str, what: &str) -> String {
        format!("runner-{worker}-agent-receives-{what}")
    }
    /// Both ends of a conversation's end and the next one's beginning (a clear).
    pub fn conversation_ended(worker: &str) -> String {
        format!("runner-{worker}-conversation-ended")
    }
    /// The runner is held where it lets nothing be handed over.
    pub fn runner_busy(worker: &str) -> String {
        format!("runner-{worker}-held")
    }
    /// The runner has recorded an exit or a stop, and has not told the daemon.
    pub fn end_recorded(worker: &str) -> String {
        format!("runner-{worker}-end-recorded")
    }
    /// A resume has found the worker free and is about to start its agent.
    pub fn resume_before_start(worker: &str) -> String {
        format!("resume-{worker}-before-start")
    }
    /// The daemon has taken a message and has not said so; or the runner has.
    pub fn daemon_took_message() -> &'static str {
        "daemon-took-message"
    }
    pub fn runner_took_message() -> &'static str {
        "runner-took-message"
    }
    /// A runner has declined an ask and has not told the daemon.
    pub fn ask_declined(worker: &str) -> String {
        format!("runner-{worker}-ask-declined")
    }
    /// The policy that tells a worker that the record of its run cannot be read is held before it sends: the session has the damage,
    /// and the worker has not heard.
    pub fn damage_told() -> &'static str {
        "session-told-worker-damage"
    }
    /// The start of a worker's agent is held before the agent is launched.
    pub fn before_launch(worker: &str) -> String {
        format!("runner-{worker}-before-launch")
    }
}
