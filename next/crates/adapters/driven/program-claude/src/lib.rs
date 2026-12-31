//! Claude Code as an agent program: ctxloom-next's adapter for it, over the shared `engine-claude` (today's ctxloom uses that one too, so
//! what both use is in it). All that ctxloom-next knows of this program stands here: its adapter and hooks, its conversations and the
//! files in them, its plugins and settings, its permission modes, the question to its model, the layer of the image it is installed by.
//! The port is `program-ports`, and it names no program.

mod conversations;
mod mode;
mod model;
mod plugins;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_claude::Claude;
use engine_ports::{Engine, RunningAgents, TerminalWake};
use file_system::Fs;
use process_env::EnvSnapshot;
use program_ports::{Adapter, AgentProgram, Heard, Lent, ProgramImage};
use worker_ports::{ConversationAt, Conversations, Mode, Model};

pub use mode::claude_mode;

/// Claude Code.
pub struct ClaudeCode;

impl ClaudeCode {
    fn with_plugins(engine: Claude, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter {
        // Her own plugins are in every worker (AGENT-PLUGIN-001), read at each start so that one she installs later is in the next.
        let engine = match plugins::of_person(env, fs) {
            Some(plugins) => engine.with_person_plugins(plugins),
            None => engine,
        };
        let one = Arc::new(engine);
        Adapter {
            engine: one.clone(),
            program: one,
        }
    }
}

impl AgentProgram for ClaudeCode {
    fn name(&self) -> &'static str {
        engine_claude::NAME
    }

    fn image(&self) -> ProgramImage {
        ProgramImage {
            name: engine_claude::NAME.to_owned(),
            layer: engine_claude::CONTAINERFILE.to_owned(),
            version_command: vec![self.command().to_owned(), "--version".to_owned()],
        }
    }

    fn command(&self) -> &'static str {
        "claude"
    }

    fn protected_files(&self) -> Vec<program_ports::ProtectedFile> {
        let file = |name| program_ports::ProtectedFile {
            name,
            directory: false,
            needs_ignore_file: false,
        };
        vec![
            file(".mcp.json"),
            program_ports::ProtectedFile {
                name: ".claude",
                directory: true,
                needs_ignore_file: false,
            },
        ]
    }

    fn adapter(&self, here: Option<&Path>, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter {
        let engine = match here {
            Some(path) => Claude::calling(&path.display().to_string()).refusing_blocked_prompts(),
            None => Claude::new(),
        };
        Self::with_plugins(engine, env, fs)
    }

    fn adapter_without_callbacks(&self, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter {
        Self::with_plugins(
            Claude::new().refusing_blocked_prompts().without_callbacks(),
            env,
            fs,
        )
    }

    fn engine_calling(&self, program: &str) -> Arc<dyn Engine> {
        Arc::new(Claude::calling(program))
    }

    fn wake(&self) -> Arc<dyn TerminalWake> {
        Arc::new(engine_claude::TerminalWake)
    }

    fn prompts_off(&self, settings: Option<&str>) -> bool {
        engine_claude::prompts_off(settings)
    }

    fn mode(&self, settings: Option<&str>) -> Mode {
        claude_mode(settings)
    }

    fn conversations(&self, fs: Arc<dyn Fs>, lent: Lent) -> Arc<dyn Conversations> {
        Arc::new(conversations::ClaudeConversations::new(fs, lent))
    }

    fn conversation_is_there(&self, fs: Arc<dyn Fs>, lent: Lent, at: &ConversationAt) -> bool {
        conversations::ClaudeConversations::new(fs, lent).is_there(at)
    }

    fn conversation_file(&self, home: &Path, folder: &str, conversation: &str) -> Option<PathBuf> {
        engine_claude::transcript_file(home, folder, conversation)
    }

    fn system_prompt_of(
        &self,
        fs: &dyn Fs,
        home: &Path,
        folder: &str,
        conversation: &str,
    ) -> Option<String> {
        engine_claude::system_prompt_of(fs, home, folder, conversation)
    }

    fn hear(&self, event: &str, payload: &str, ids_in: &dyn Fn(&str) -> Vec<String>) -> Heard {
        Heard {
            seen: engine_claude::terminal_observation(event, payload, ids_in),
            context_lost: engine_claude::context_lost(event, payload),
            compaction: matches!(event, "PreCompact" | "PostCompact"),
            takes_context: matches!(event, "UserPromptSubmit" | "PostToolUse"),
        }
    }

    fn hook_answer(&self, event: &str, text: &str) -> Vec<u8> {
        engine_claude::hook_answer_with(event, text)
    }

    fn running(&self, fs: Arc<dyn Fs>) -> Arc<dyn RunningAgents> {
        Arc::new(engine_claude::Processes::new(fs))
    }

    fn model(&self, fs: Arc<dyn Fs>, env: EnvSnapshot) -> Box<dyn Model> {
        Box::new(model::ClaudeModel::new(fs, env))
    }

    fn persons_plugins(&self, env: &EnvSnapshot, fs: &dyn Fs) -> Option<std::path::PathBuf> {
        plugins::of_person(env, fs).map(|p| std::path::PathBuf::from(p.plugins_dir))
    }

    fn plan_token(&self) -> &'static str {
        // The first of the credential variables: what `claude setup-token` makes.
        engine_claude::CHILD_CREDENTIAL_ENV[0]
    }

    fn credential_names(&self) -> &'static [&'static str] {
        engine_claude::CHILD_CREDENTIAL_ENV
    }

    fn secret_files(&self) -> [&'static str; 2] {
        [engine_claude::MCP_CONFIG_FILE, engine_claude::HOOKS_FILE]
    }

    fn waits_out_limit_variable(&self) -> &'static str {
        engine_claude::RETRY_WATCHDOG
    }

    fn messages(&self) -> (&'static str, &'static str) {
        engine_claude::EN_US
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
