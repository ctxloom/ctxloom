//! The one place that names an agent program's adapter. The composition root chooses by the program's name (the word a role's
//! `engine` carries: [`named`]); the runner and the rest of this program know the port ([`AgentProgram`]) and the types of the ports it
//! hands out, never the adapter's crate. `tests/one_program.rs` holds that: nothing outside this folder names `engine_claude`.
//!
//! No second program is here and no setting chooses one: [`named`] knows the one adapter this program has.

mod conversations;
mod image;
mod links;
mod mode;
mod model;
mod plugins;

use std::path::Path;
use std::sync::Arc;

use engine_claude::Claude;
use engine_ports::{ChildObservation, Engine, RunningAgents, TerminalWake};
use file_system::Fs;
use process_env::EnvSnapshot;
use worker_ports::{ConversationAt, Conversations, Mode, Model};
use worker_runner::Program;

pub use conversations::program_folder;
pub use image::{image_programs, own_base};
pub use mode::claude_mode;

/// What a program's adapter is, as the runner takes it: one object seen as the engine and as the child engine.
pub struct Adapter {
    pub engine: Arc<dyn Engine>,
    pub program: Arc<dyn Program>,
}

/// What hooks of the program's agent say, read by its adapter.
pub struct Heard {
    /// What the hook says of the agent's session or turns, if anything.
    pub seen: Option<ChildObservation>,
    /// Whether the agent's context was lost (a clear, a compaction) and begins empty.
    pub context_lost: bool,
}

/// An agent program as the rest of this program knows it: what it does, in the words of the ports.
pub trait AgentProgram: Send + Sync {
    /// The program's name, as a role names it.
    fn name(&self) -> &'static str;
    /// The adapter, its hooks and tools calling `here` (a program that runs this one wherever the agent's path goes), and the person's
    /// own plugins in every worker, read at each start so that one installed later is in the next.
    fn adapter(&self, here: Option<&Path>, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter;
    /// The adapter as the library reads it: calling `program`, with no person's plugins.
    fn engine_calling(&self, program: &str) -> Arc<dyn Engine>;
    /// How the person's terminal is woken to take a message.
    fn wake(&self) -> Arc<dyn TerminalWake>;
    /// Whether the role's settings leave the prompts off.
    fn prompts_off(&self, settings: Option<&str>) -> bool;
    /// What the role's settings say of the program's permission mode.
    fn mode(&self, settings: Option<&str>) -> Mode;
    /// The program's conversations, read through `fs`.
    fn conversations(&self, fs: Arc<dyn Fs>) -> Arc<dyn Conversations>;
    /// Whether the conversation `at` names is there to be resumed.
    fn conversation_is_there(&self, fs: Arc<dyn Fs>, at: &ConversationAt) -> bool;
    /// The guidance a conversation was begun with, as its own file holds it.
    fn system_prompt_of(
        &self,
        fs: &dyn Fs,
        home: &Path,
        folder: &str,
        conversation: &str,
    ) -> Option<String>;
    /// What a hook of the agent says.
    fn hear(&self, event: &str, payload: &str, ids_in: &dyn Fn(&str) -> Vec<String>) -> Heard;
    /// The answer of a hook that gives the agent `text` as context.
    fn hook_answer(&self, event: &str, text: &str) -> Vec<u8>;
    /// The processes of the program's agents that outlive their runner.
    fn running(&self, fs: Arc<dyn Fs>) -> Arc<dyn RunningAgents>;
    /// A model of the program, asked once (a title).
    fn model(&self, fs: Arc<dyn Fs>, env: EnvSnapshot) -> Box<dyn Model>;
    /// The variables by which a child's login is handed on, by name.
    fn credential_names(&self) -> &'static [&'static str];
    /// The files of a worker's home that can hold a secret.
    fn secret_files(&self) -> [&'static str; 2];
    /// The variable by which a test says that its stand-in agent waits out its limit.
    #[cfg(feature = "test-support")]
    fn waits_out_limit_variable(&self) -> &'static str;
    /// The program's own message catalog (Fluent, en-US).
    fn messages(&self) -> (&'static str, &'static str);
}

/// The adapters this program has.
static PROGRAMS: [&dyn AgentProgram; 1] = [&ClaudeCode];

/// The program that `name` names (the engine of a role), if this program has an adapter for it.
pub fn named(name: &str) -> Option<&'static dyn AgentProgram> {
    PROGRAMS.iter().copied().find(|p| p.name() == name)
}

/// The program that is run when no other is named: the only one there is.
pub fn chosen() -> &'static dyn AgentProgram {
    PROGRAMS[0]
}

struct ClaudeCode;

impl AgentProgram for ClaudeCode {
    fn name(&self) -> &'static str {
        engine_claude::NAME
    }

    fn adapter(&self, here: Option<&Path>, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter {
        let engine = match here {
            Some(path) => Claude::calling(&path.display().to_string()).refusing_blocked_prompts(),
            None => Claude::new(),
        };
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

    fn conversations(&self, fs: Arc<dyn Fs>) -> Arc<dyn Conversations> {
        Arc::new(conversations::ClaudeConversations::new(fs))
    }

    fn conversation_is_there(&self, fs: Arc<dyn Fs>, at: &ConversationAt) -> bool {
        conversations::ClaudeConversations::new(fs).is_there(at)
    }

    fn system_prompt_of(
        &self,
        fs: &dyn Fs,
        home: &Path,
        folder: &str,
        conversation: &str,
    ) -> Option<String> {
        // Its file is the agent's: a link in it or on the way to it is not followed.
        let file = engine_claude::transcript_file(home, folder, conversation)?;
        links::clear_or_say(fs, home, &file)
            .then(|| engine_claude::system_prompt_of(fs, home, folder, conversation))
            .flatten()
    }

    fn hear(&self, event: &str, payload: &str, ids_in: &dyn Fn(&str) -> Vec<String>) -> Heard {
        Heard {
            seen: engine_claude::terminal_observation(event, payload, ids_in),
            context_lost: engine_claude::context_lost(event, payload),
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

    fn credential_names(&self) -> &'static [&'static str] {
        engine_claude::CHILD_CREDENTIAL_ENV
    }

    fn secret_files(&self) -> [&'static str; 2] {
        [engine_claude::MCP_CONFIG_FILE, engine_claude::HOOKS_FILE]
    }

    #[cfg(feature = "test-support")]
    fn waits_out_limit_variable(&self) -> &'static str {
        engine_claude::RETRY_WATCHDOG
    }

    fn messages(&self) -> (&'static str, &'static str) {
        engine_claude::EN_US
    }
}

#[cfg(test)]
#[path = "mod.test.rs"]
mod tests;
