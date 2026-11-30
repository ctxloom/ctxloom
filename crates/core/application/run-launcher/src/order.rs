//! What a launch is made from: the engine, the assembled context, the prompt
//! and the environment of the caller. An [`Order`] is READ from the stream
//! (`crate::record::order_of`: the run's recorded spec and its session's
//! events), never handed to the launcher; it is a value, not a table.

use std::collections::BTreeMap;
use std::fmt;

/// One launch's inputs.
#[derive(Clone, PartialEq, Eq)]
pub struct Order {
    /// The session's name, the directory it is recorded in.
    pub harp: String,
    /// The engine that drives the turn, by name.
    pub engine: String,
    /// The assembled context the engine is handed.
    pub context: String,
    pub prompt: String,
    /// The caller's environment: the engine passes on only what it allows.
    pub env: BTreeMap<String, String>,
    /// The user's own home, as the composition root resolved it (the
    /// platform's home variable); none when unset.
    pub user_home: Option<String>,
    /// The live project: where the turn's command runs, unless the
    /// workspace axis places it in a checkout of its own (`workspace`).
    pub cwd: Option<String>,
    /// What the run asks of the workspace axis; the launcher places the
    /// engine (`crate::place_workspace`).
    pub workspace: crate::Workspace,
    /// The human's terminal session, not a turn: the engine's command is
    /// given her terminal and the prompt may be empty.
    pub interactive: bool,
    /// The agent's model; empty names none (the engine's own default).
    pub model: String,
    /// The agent's effort level; empty names none.
    pub effort: String,
    /// The agent's permissions document for the engine, JSON text in the
    /// order it was written (owner rulings 135, 137: the engine's own
    /// document, handed to it verbatim, never checked); none, no document.
    pub permissions: Option<String>,
    /// How the config says the engine is run: program, session home,
    /// credential source, environment passthrough (names and paths only).
    pub settings: run_ports::EngineSettings,
    /// The project's `.env` as the plan found it, for the templates of
    /// `settings.env` that read it (owner rulings 2026-11-27).
    pub dotenv: run_ports::ProjectDotenv,
    /// The names the run itself set in `env` for the engine (owner ruling
    /// 78b): no environment entry replaces them (`run_ports::apply_env`).
    pub owned: Vec<String>,
    /// The user's git identity, seeded into the session home's `.gitconfig`
    /// when it has none (owner ruling 112: the engine's HOME is the session
    /// home); none known, nothing is seeded.
    pub git_user: Option<run_ports::GitUser>,
    /// The engine's own session the launch resumes (owner ruling 115, `run
    /// --session`); none, the engine starts one.
    pub resume: Option<String>,
    /// What the launch carries besides the context, from the run's
    /// selection (`DryRun.surfaces`).
    pub surfaces: run_ports::LaunchSurfaces,
}

impl fmt::Debug for Order {
    /// The environment's names alone: an order is logged, no value of it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Order")
            .field("harp", &self.harp)
            .field("engine", &self.engine)
            .field("context", &self.context)
            .field("prompt", &self.prompt)
            .field("env", &run_ports::RedactedEnv(&self.env))
            .field("user_home", &self.user_home)
            .field("cwd", &self.cwd)
            .field("workspace", &self.workspace)
            .field("interactive", &self.interactive)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("permissions", &self.permissions)
            .field("settings", &self.settings)
            .field("dotenv", &self.dotenv)
            .field("owned", &self.owned)
            .field("git_user", &self.git_user)
            .field("resume", &self.resume)
            .field("surfaces", &self.surfaces)
            .finish()
    }
}
