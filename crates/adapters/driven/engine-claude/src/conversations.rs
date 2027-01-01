//! What Claude's adapter knows of its conversations, as the runner's port for it: the adapter says where the file is and what is
//! in it, and which variables a launch sets; nothing else of Claude is here.

use std::sync::Arc;

use engine_ports::{ConversationAt, Conversations, LaunchVariables, Lent, Looked};
use file_system::Fs;

use crate::{conversation_holds, go_on_variables, transcript_file, RETRY_WATCHDOG};

/// Claude's conversations, read through the host's file system.
pub struct ClaudeConversations {
    fs: Arc<dyn Fs>,
    lent: Lent,
}

impl ClaudeConversations {
    pub fn new(fs: Arc<dyn Fs>, lent: Lent) -> ClaudeConversations {
        ClaudeConversations { fs, lent }
    }
}

impl Conversations for ClaudeConversations {
    /// A key is a message's id. A child is given it as the uuid of its line (`program_id`), a person's worker as the tag of the hook's
    /// text; both are looked for, since the record is the same file. What cannot be read is not held.
    fn holds(&self, at: &ConversationAt, keys: &[String]) -> Looked {
        let ids: Vec<String> = keys
            .iter()
            .map(|key| (self.lent.program_id)(&at.worker, key))
            .collect();
        let directory = at.directory.display().to_string();
        if !self.clear(at, &directory) {
            return Looked::lacking(keys.len());
        }
        conversation_holds(
            &*self.fs,
            &at.home,
            &directory,
            &at.conversation,
            &ids,
            keys,
            &self.lent.ids_in,
        )
    }

    fn guidance_held(&self, at: &ConversationAt) -> Option<engine_ports::HeldGuidance> {
        let directory = at.directory.display().to_string();
        if !self.clear(at, &directory) {
            return None;
        }
        let mut held = crate::guidance_held(&*self.fs, &at.home, &directory, &at.conversation)?;
        held.servers = crate::servers_of_home(&*self.fs, &at.home);
        Some(held)
    }

    fn last_turn_open(&self, at: &ConversationAt) -> bool {
        let directory = at.directory.display().to_string();
        self.clear(at, &directory)
            && crate::last_turn_open(&*self.fs, &at.home, &directory, &at.conversation)
    }

    fn waits_out_limit(&self, env: &std::collections::BTreeMap<String, String>) -> bool {
        env.get(RETRY_WATCHDOG).map(String::as_str) == Some("1")
    }

    fn launch_variables(&self, go_on: bool) -> LaunchVariables {
        go_on_variables(go_on)
    }
}

impl ClaudeConversations {
    /// Whether the conversation file of `at` can be read: no link is in it or on the way to it from the worker's home (the refusal is
    /// said on the runner's log). A conversation whose file cannot be named is nothing to refuse.
    fn clear(&self, at: &ConversationAt, directory: &str) -> bool {
        transcript_file(&at.home, directory, &at.conversation)
            .is_none_or(|path| (self.lent.clear)(&*self.fs, &at.home, &path))
    }

    /// Whether the conversation `at` names is there to be resumed: a program that went before anything was written to it (no login, a
    /// wrong option) made none, and `--resume` of it would fail at every start.
    pub fn is_there(&self, at: &ConversationAt) -> bool {
        let directory = at.directory.display().to_string();
        self.clear(at, &directory)
            && transcript_file(&at.home, &directory, &at.conversation)
                .is_none_or(|path| self.is_whole(&path))
    }

    /// Whether the conversation's file can be read and ends a whole line: one that is half written (its last line is cut) is no
    /// conversation to resume.
    fn is_whole(&self, path: &std::path::Path) -> bool {
        let Ok(text) = self.fs.read_to_string(path) else {
            return false;
        };
        text.lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .is_none_or(|last| serde_json::from_str::<serde_json::Value>(last).is_ok())
    }
}

#[cfg(test)]
#[path = "conversations.test.rs"]
mod file_tests;
