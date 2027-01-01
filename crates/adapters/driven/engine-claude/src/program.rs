//! Claude Code as an agent program: the one description of it, over the rest of this crate. What ctxloom knows of this program stands
//! in this crate: its adapter and hooks, its conversations and the files in them, its plugins and settings, its permission modes, the
//! question to its model, the layer of the image it is installed by. The port is `engine_ports::AgentProgram`.

use std::path::Path;
use std::sync::Arc;

use engine_ports::{
    Adapter, AgentProgram, ConversationAt, Conversations, Engine, Heard, Lent, Mode, Model,
    ProgramImage, RunningAgents, TerminalWake,
};
use file_system::Fs;
use process_env::EnvSnapshot;

use crate::conversations::ClaudeConversations;
use crate::model::ClaudeModel;
use crate::{plugins, Claude};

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
    fn child_deliveries(&self) -> &'static [agent_feed_port::MessageDelivery] {
        use engine_ports::ChildEngine as _;
        Claude::new().deliveries()
    }

    fn name(&self) -> &'static str {
        crate::NAME
    }

    fn image(&self) -> ProgramImage {
        ProgramImage {
            name: crate::NAME.to_owned(),
            layer: crate::CONTAINERFILE.to_owned(),
            version_command: vec![self.command().to_owned(), "--version".to_owned()],
        }
    }

    fn command(&self) -> &'static str {
        "claude"
    }

    fn protected_files(&self) -> Vec<engine_ports::ProtectedFile> {
        let file = |name| engine_ports::ProtectedFile {
            name,
            directory: false,
            needs_ignore_file: false,
        };
        vec![
            file(".mcp.json"),
            engine_ports::ProtectedFile {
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
        Arc::new(crate::TerminalWake)
    }

    fn prompts_off(&self, settings: Option<&str>) -> bool {
        crate::prompts_off(settings)
    }

    fn mode(&self, settings: Option<&str>) -> Mode {
        crate::mode(settings)
    }

    fn conversations(&self, fs: Arc<dyn Fs>, lent: Lent) -> Arc<dyn Conversations> {
        Arc::new(ClaudeConversations::new(fs, lent))
    }

    fn conversation_is_there(&self, fs: Arc<dyn Fs>, lent: Lent, at: &ConversationAt) -> bool {
        ClaudeConversations::new(fs, lent).is_there(at)
    }

    fn hear(&self, event: &str, payload: &str, ids_in: &dyn Fn(&str) -> Vec<String>) -> Heard {
        Heard {
            word: crate::terminal_word(event, payload, ids_in),
            seen: crate::terminal_observation(event, payload, ids_in),
            context_lost: crate::context_lost(event, payload),
            compacted: event == "PostCompact",
            guidance: crate::guidance_hook(event),
        }
    }

    fn hook_answer(&self, event: &str, text: &str) -> Vec<u8> {
        crate::hook_answer_with(event, text)
    }

    fn running(&self, fs: Arc<dyn Fs>) -> Arc<dyn RunningAgents> {
        Arc::new(crate::Processes::new(fs))
    }

    fn model(&self, fs: Arc<dyn Fs>, env: EnvSnapshot) -> Box<dyn Model> {
        Box::new(ClaudeModel::new(fs, env))
    }

    fn persons_plugins(&self, env: &EnvSnapshot, fs: &dyn Fs) -> Option<std::path::PathBuf> {
        plugins::of_person(env, fs).map(|p| std::path::PathBuf::from(p.plugins_dir))
    }

    fn plan_token(&self) -> &'static str {
        // The first of the credential variables: what `claude setup-token` makes.
        crate::CHILD_CREDENTIAL_ENV[0]
    }

    fn credential_names(&self) -> &'static [&'static str] {
        crate::CHILD_CREDENTIAL_ENV
    }

    fn secret_files(&self) -> &'static [&'static str] {
        &[crate::MCP_CONFIG_FILE, crate::HOOKS_FILE]
    }

    fn messages(&self) -> (&'static str, &'static str) {
        crate::EN_US
    }
}

#[cfg(test)]
#[path = "program.test.rs"]
mod tests;
