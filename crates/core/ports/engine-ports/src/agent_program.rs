//! An agent program as the rest of ctxloom knows it: what it does, in the words of the ports. The composition root chooses an adapter
//! by the program's name (the word a role's `engine` carries); everything else knows this port and the types of the ports it hands
//! out, never an adapter's crate. This description names no program.

use std::path::Path;
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;

use crate::{
    ChildEngine, ChildObservation, ConversationAt, Conversations, Engine, Mode, Model,
    RunningAgents, TerminalWake,
};

/// One program's adapter, in the two ways a body drives it: a turn and its terminal (`Engine`) and a child on pipes (`ChildEngine`).
/// An adapter is usually both, and one object.
pub trait Program: Engine + ChildEngine {}
impl<T: Engine + ChildEngine + ?Sized> Program for T {}

/// A file or directory of a program's own settings at the root of a project, which an agent in a container may not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtectedFile {
    pub name: &'static str,
    /// It is a directory.
    pub directory: bool,
    /// The program does not start in this directory, read-only and empty, without an ignore file inside it.
    pub needs_ignore_file: bool,
}

/// What a program's adapter is, as the runner takes it: one object seen as the engine and as the child engine.
pub struct Adapter {
    pub engine: Arc<dyn Engine>,
    pub program: Arc<dyn Program>,
}

/// A hook that takes a text into the agent's conversation from its answer: where guidance that changed is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuidanceHook {
    /// The hook comes in the middle of a turn, after a tool's call: only what a compaction took is given there, and every other change
    /// waits for the next prompt.
    pub mid_turn: bool,
    /// How many characters one answer of the hook may have.
    pub room: usize,
}

/// What hooks of the program's agent say, read by its adapter.
pub struct Heard {
    /// What the hook says of a turn, as a word for the run; the turn's own words, not a session's life.
    pub word: Option<crate::TurnWord>,
    /// What the hook says of the agent's session or turns, if anything.
    pub seen: Option<ChildObservation>,
    /// Whether the agent's context was lost (a clear, a compaction) and begins empty.
    pub context_lost: bool,
    /// Whether the hook says that a compaction is done: what hooks gave into the conversation is gone from it, and the guidance that
    /// changed since is given again. Not the hook that says one is about to begin, which can still be stopped.
    pub compacted: bool,
    /// Whether the agent takes text from the answer to this hook as guidance, and how.
    pub guidance: Option<GuidanceHook>,
}

/// What the composition root lends an adapter, that an adapter (which sees ports alone) may not take from the crates that have it.
#[derive(Clone, Copy)]
pub struct Lent {
    /// The id the program knows a message by: a function of the worker's name and the message's id, the same in the next run of the
    /// worker.
    pub program_id: fn(&str, &str) -> String,
    /// The ids of the messages that a prompt carries, in its tags.
    pub ids_in: fn(&str) -> Vec<String>,
    /// Whether the way from `base` (a folder that ctxloom made) down to a file of the agent holds no link: where one is, the read is
    /// refused and the link named on the runner's log.
    pub clear: fn(&dyn Fs, &Path, &Path) -> bool,
}

/// What an agent program says of the image it runs in: the instructions that lay it on a base, and the command that tries its version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramImage {
    /// The program's name, as a role names it.
    pub name: String,
    /// The instructions of the layer that installs the program on a base.
    pub layer: String,
    /// The command that prints the program's version.
    pub version_command: Vec<String>,
}

/// An agent program as the rest of ctxloom knows it.
pub trait AgentProgram: Send + Sync {
    /// The program's name, as a role names it.
    fn name(&self) -> &'static str;
    /// What the program says of the image it runs in.
    fn image(&self) -> ProgramImage;
    /// The files of its own settings at the root of a project (hooks, servers, permissions), which an agent in a container may not change.
    fn protected_files(&self) -> Vec<ProtectedFile>;
    /// The program as a command of its own is called (the program that a role runs when it names none).
    fn command(&self) -> &'static str;
    /// The adapter, its hooks and tools calling `here` (a program that runs this one wherever the agent's path goes), and the person's
    /// own plugins in every worker, read at each start so that one installed later is in the next.
    fn adapter(&self, here: Option<&Path>, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter;
    /// The adapter for an agent in a container, where ctxloom's own program is not: its homes name none of ctxloom's callbacks, servers or
    /// tools, and what an author's hook or server says stays. The person's own plugins are in it as in [`AgentProgram::adapter`].
    fn adapter_without_callbacks(&self, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter;
    /// The adapter as the library reads it: calling `program`, with no person's plugins.
    fn engine_calling(&self, program: &str) -> Arc<dyn Engine>;
    /// The ways of delivery that the program takes a message in as a child on pipes; the terminal's are [`TerminalWake::deliveries`].
    fn child_deliveries(&self) -> &'static [agent_feed_port::MessageDelivery];
    /// How the person's terminal is woken to take a message.
    fn wake(&self) -> Arc<dyn TerminalWake>;
    /// Whether the role's settings leave the prompts off.
    fn prompts_off(&self, settings: Option<&str>) -> bool;
    /// What the role's settings say of the program's permission mode.
    fn mode(&self, settings: Option<&str>) -> Mode;
    /// The program's conversations, read through `fs`.
    fn conversations(&self, fs: Arc<dyn Fs>, lent: Lent) -> Arc<dyn Conversations>;
    /// Whether the conversation `at` names is there to be resumed.
    fn conversation_is_there(&self, fs: Arc<dyn Fs>, lent: Lent, at: &ConversationAt) -> bool;
    /// What a hook of the agent says.
    fn hear(&self, event: &str, payload: &str, ids_in: &dyn Fn(&str) -> Vec<String>) -> Heard;
    /// The answer of a hook that gives the agent `text` as context.
    fn hook_answer(&self, event: &str, text: &str) -> Vec<u8>;
    /// The processes of the program's agents that outlive their runner.
    fn running(&self, fs: Arc<dyn Fs>) -> Arc<dyn RunningAgents>;
    /// A model of the program, asked once (a title).
    fn model(&self, fs: Arc<dyn Fs>, env: EnvSnapshot) -> Box<dyn Model>;
    /// The variable that holds the token of the person's plan, the login that an agent in a container is given: by name, never its value.
    fn plan_token(&self) -> &'static str;
    /// The folder of the person's own plugins of the program, where there is one: what an agent in a container is shown read-only, at the
    /// same path. None for a program that has none.
    fn persons_plugins(&self, _env: &EnvSnapshot, _fs: &dyn Fs) -> Option<std::path::PathBuf> {
        None
    }
    /// The variables by which a child's login is handed on, by name.
    fn credential_names(&self) -> &'static [&'static str];
    /// The files of a worker's home that can hold a secret.
    fn secret_files(&self) -> &'static [&'static str];
    /// The program's own message catalog (Fluent, en-US).
    fn messages(&self) -> (&'static str, &'static str);
}
