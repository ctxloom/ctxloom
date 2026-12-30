//! What Claude's adapter knows of its conversations, as the runner's port for it: the adapter says where the file is and what is
//! in it, and which variables a launch sets; nothing else of Claude is here.

use std::sync::Arc;

use engine_claude::{conversation_holds, go_on_variables, Holds};
use file_system::Fs;
use worker_ports::{ConversationAt, Conversations, Holding, LaunchVariables, Looked, MessageId};

/// Claude's conversations, read through the host's file system.
pub struct ClaudeConversations {
    fs: Arc<dyn Fs>,
}

impl ClaudeConversations {
    pub fn new(fs: Arc<dyn Fs>) -> ClaudeConversations {
        ClaudeConversations { fs }
    }
}

impl Conversations for ClaudeConversations {
    /// A key is a message's id. A child is given it as the uuid of its line (`program_id`), a person's worker as the tag of the hook's
    /// text; both are looked for, since the record is the same file. What cannot be read is not held.
    fn holds(&self, at: &ConversationAt, keys: &[String]) -> Looked {
        let ids: Vec<String> = keys
            .iter()
            .map(|key| worker_runner::program_id(&at.worker, &MessageId::from(key.as_str())))
            .collect();
        let directory = at.directory.display().to_string();
        if !self.clear(at, &directory) {
            return Looked::lacking(keys.len());
        }
        let looked = conversation_holds(
            &*self.fs,
            &at.home,
            &at.directory.display().to_string(),
            at.conversation.as_str(),
            &ids,
            keys,
            &runner_app::ids_in,
        );
        Looked {
            holding: looked
                .holds
                .into_iter()
                .map(|h| match h {
                    Holds::Held => Holding::Holds,
                    Holds::NotHeld | Holds::CannotSay => Holding::Lacks,
                })
                .collect(),
            turn_over: looked.turn_over,
            answer: looked.answer,
        }
    }

    fn waits_out_limit(&self, env: &std::collections::BTreeMap<String, String>) -> bool {
        env.get(engine_claude::RETRY_WATCHDOG).map(String::as_str) == Some("1")
    }

    fn launch_variables(&self, go_on: bool) -> LaunchVariables {
        let own = |pairs: Vec<(&str, &str)>| {
            pairs
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect()
        };
        let variables = go_on_variables(go_on);
        LaunchVariables {
            set: own(variables.set),
            unset: variables.unset.into_iter().map(str::to_owned).collect(),
            defaults: own(variables.defaults),
        }
    }
}

impl ClaudeConversations {
    /// Whether the conversation file of `at` can be read: no link is in it or on the way to it from the worker's home (the refusal is
    /// said on the runner's log). A conversation whose file cannot be named is nothing to refuse.
    fn clear(&self, at: &ConversationAt, directory: &str) -> bool {
        engine_claude::transcript_file(&at.home, directory, at.conversation.as_str())
            .is_none_or(|path| super::links::clear_or_say(&*self.fs, &at.home, &path))
    }

    /// Whether the conversation `at` names is there to be resumed: a program that went before anything was written to it (no login, a
    /// wrong option) made none, and `--resume` of it would fail at every start.
    pub fn is_there(&self, at: &ConversationAt) -> bool {
        let directory = at.directory.display().to_string();
        self.clear(at, &directory)
            && engine_claude::transcript_file(&at.home, &directory, at.conversation.as_str())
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

/// The folder of a run, as the program names its conversations by it: the working directory without a trailing separator. A folder
/// that ends in one (the daemon's tree path does) is named by the program as the one without, and its conversation is not found.
pub fn program_folder(folder: &str) -> std::path::PathBuf {
    std::path::Path::new(folder).components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_trailing_separator_is_the_folder_the_program_names() {
        assert_eq!(
            program_folder("/data/trees/brisk-copper-moth/")
                .display()
                .to_string(),
            "/data/trees/brisk-copper-moth"
        );
        assert_eq!(program_folder("/work").display().to_string(), "/work");
    }
}

#[cfg(test)]
#[path = "conversations.test.rs"]
mod file_tests;
