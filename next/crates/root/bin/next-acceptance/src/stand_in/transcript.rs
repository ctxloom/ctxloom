//! The conversation file of the stand-in agent, written as the real program writes it where ctxloom reads it: under its
//! configuration folder (`CLAUDE_CONFIG_DIR`), in `projects/<working directory with every character that is not an ASCII letter,
//! digit or `-` made a `-`>/<session>.jsonl`, a line of JSON for each thing. Recorded (claude 2.1.358, read from real files with
//! Haiku in a throwaway home): a `user` line with the message's `uuid` when the agent takes a message to begin a turn; an
//! `attachment` of type `queued_command` with `source_uuid` when a message sent into a running turn is taken; an `assistant` line
//! whose `stop_reason` is `end_turn` when a turn ends and `tool_use` when it calls a tool; nothing at all for a message that only
//! waits in the agent's queue. Assumed: the text of the `user` line is `message.content`, and the interrupt's marker line.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The file of one session of one agent, if the agent was told where its configuration is.
#[derive(Clone, Debug)]
pub struct Transcript {
    home: Option<PathBuf>,
    folder: String,
    session: String,
}

/// What a resumed agent finds in its conversation file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No file, or nothing in it: nothing to go on with.
    Nothing,
    /// The last turn ended.
    Ended,
    /// The last turn was cut: the texts of the messages it took, in order, and the ids of those that had one.
    Cut {
        texts: Vec<String>,
        ids: Vec<String>,
    },
}

/// What a conversation holds of a message id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    No,
    /// It is in a turn that ended.
    Answered,
    /// It is in the last turn, which was cut.
    Unanswered,
}

/// claude's name for the folder of a working directory.
fn folder_of(cwd: &str) -> String {
    cwd.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

impl Transcript {
    pub fn new(config_dir: Option<String>, cwd: &str, session: &str) -> Transcript {
        Transcript {
            home: config_dir.filter(|d| !d.is_empty()).map(PathBuf::from),
            folder: folder_of(cwd),
            session: session.to_owned(),
        }
    }

    /// A new conversation begins (`/clear`).
    pub fn begin_session(&mut self, session: &str) {
        session.clone_into(&mut self.session);
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|home| {
            home.join("projects")
                .join(&self.folder)
                .join(format!("{}.jsonl", self.session))
        })
    }

    fn append(&self, line: &Value) {
        let Some(path) = self.path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        else {
            return;
        };
        // One write for the line and its end, so that a kill leaves a whole line or none.
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }

    /// The agent took a message to begin a turn.
    pub fn took(&self, id: Option<&str>, text: &str) {
        let mut line = json!({"type":"user","message":{"role":"user","content":text}});
        if let Some(id) = id {
            line["uuid"] = Value::from(id);
        }
        self.append(&line);
    }

    /// The agent took a message that was sent into the turn that runs.
    pub fn joined(&self, id: Option<&str>, text: &str) {
        self.append(&json!({"type":"attachment","attachment":{
            "type":"queued_command","prompt":text,"source_uuid":id,"commandMode":"prompt"}}));
    }

    /// The system prompt that the conversation carries, as the file shows it (measured, 2.1.358): the attachment `prompt_snapshot`, the
    /// parts of the prompt in a list, the text of `--append-system-prompt-file` being one of them. A conversation begins with one, and a
    /// compaction writes another after its boundary; a resume writes none, and keeps the one it began with.
    pub fn snapshot(&self, text: &str) {
        self.append(&json!({"type":"attachment","attachment":{
            "type":"prompt_snapshot","systemPrompt":["You are an agent.", text]}}));
    }

    /// A compaction is done: the line that Claude writes at its boundary. What hooks gave stands before it, and nowhere after.
    pub fn compacted(&self) {
        self.append(&json!({"type":"system","subtype":"compact_boundary",
            "compactMetadata":{"trigger":"manual"}}));
    }

    /// A hook added `text` to the conversation: the line that claude writes for it before the model is asked (measured, 2.1.358: an
    /// `attachment` of type `hook_additional_context` with the text in `content`). A hook in the middle of a turn is written as a
    /// `hook_success` line by claude; the stand-in writes this one for both, and the adapter reads either.
    pub fn hook_gave(&self, text: &str) {
        self.append(&json!({"type":"attachment","attachment":{
            "type":"hook_additional_context","content":[text],"hookEvent":"UserPromptSubmit"}}));
    }

    pub fn called_a_tool(&self) {
        self.append(
            &json!({"type":"assistant","message":{"role":"assistant","stop_reason":"tool_use"}}),
        );
    }

    pub fn ended_turn(&self, text: &str) {
        self.append(&json!({"type":"assistant","message":{
            "role":"assistant","stop_reason":"end_turn",
            "content":[{"type":"text","text":text}]}}));
    }

    /// The turn was interrupted: the marker line that claude writes, a user line with no id.
    pub fn interrupted(&self) {
        self.append(&json!({"type":"user","message":{
            "role":"user","content":"[Request interrupted by user]"},"interrupt":true}));
    }

    /// Whether the file holds the message `id`, and whether the turn that took it ended.
    pub fn holds(&self, id: &str) -> Holds {
        let Some(text) = self.path().and_then(|p| read(&p)) else {
            return Holds::No;
        };
        let named = text.lines().any(|line| {
            serde_json::from_str::<Value>(line)
                .is_ok_and(|line| line["uuid"] == id || line["attachment"]["source_uuid"] == id)
        });
        match (named, self.found()) {
            (false, _) => Holds::No,
            (true, Found::Cut { ids, .. }) if ids.iter().any(|held| held == id) => {
                Holds::Unanswered
            }
            (true, _) => Holds::Answered,
        }
    }

    /// What the file says of the last turn.
    pub fn found(&self) -> Found {
        let Some(text) = self.path().and_then(|p| read(&p)) else {
            return Found::Nothing;
        };
        let mut texts: Vec<String> = Vec::new();
        let mut ids: Vec<String> = Vec::new();
        let mut last_spoken_ended = None;
        for line in text.lines() {
            let Ok(line) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            match line["type"].as_str() {
                Some("user") if line["interrupt"] != true => {
                    if last_spoken_ended != Some(false) {
                        texts.clear();
                        ids.clear();
                    }
                    texts.push(content_of(&line["message"]["content"]));
                    ids.extend(line["uuid"].as_str().map(str::to_owned));
                    last_spoken_ended = Some(false);
                }
                Some("user") => last_spoken_ended = Some(false),
                Some("assistant") => {
                    last_spoken_ended = Some(line["message"]["stop_reason"] == "end_turn");
                }
                Some("attachment") if line["attachment"]["type"] == "queued_command" => {
                    texts.push(content_of(&line["attachment"]["prompt"]));
                    ids.extend(
                        line["attachment"]["source_uuid"]
                            .as_str()
                            .map(str::to_owned),
                    );
                }
                _ => {}
            }
        }
        match last_spoken_ended {
            None => Found::Nothing,
            Some(true) => Found::Ended,
            Some(false) => Found::Cut { texts, ids },
        }
    }
}

fn content_of(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}
