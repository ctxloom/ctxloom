//! What the body is given by the program that composes it: the program's adapter, the launcher, the host's ending, the
//! record to tell, and the environment the agent draws its credentials from.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::role_env::RoleEnv;
use engine_ports::{RedactedEnv, RunnerLauncher, TerminalWake};
use worker_ports::{Conversations, Ending, Moments, RunRecord, StartError, StartOrder};

/// The environment the runner was given for its agent: where the agent's credentials come from. The program's adapter passes
/// on the names it allows (for a child, `CHILD_CREDENTIAL_ENV` of Claude's adapter) and nothing else of it.
///
/// A value is a secret: this type's `Debug` names the variables and no value, and nothing here logs one.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ChildEnv(BTreeMap<String, String>);

impl ChildEnv {
    pub fn new(vars: BTreeMap<String, String>) -> ChildEnv {
        ChildEnv(vars)
    }

    pub(crate) fn vars(&self) -> &BTreeMap<String, String> {
        &self.0
    }
}

impl fmt::Debug for ChildEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ChildEnv")
            .field(&RedactedEnv(&self.0))
            .finish()
    }
}

/// What is made on this machine for one agent before it starts (the host's own record of a home is its adapter's; this is what the
/// runner needs of it and of the rest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surrounded {
    /// The worker's home: the folder the program takes as its configuration.
    pub home: PathBuf,
    /// Where the program was given its guidance.
    pub context_path: PathBuf,
    /// For a terminal worker: the path where the program listens for a message fed from outside, which it creates.
    pub rendezvous: PathBuf,
    /// The variables the agent is given beyond what the program's adapter passes: where its door is, and the like.
    /// Not secrets by themselves (a key stays in the file they name); they are not logged all the same.
    pub agent_env: BTreeMap<String, String>,
    /// What the role names of the environment: filled from the environment of whoever starts the agent and from the project's `.env`, and
    /// set over what the program's adapter passes, never over a name that ctxloom sets itself.
    pub role_env: RoleEnv,
}

/// Done by the host: the worker's home (the adapter says its files), the record of the agent's door, the rendezvous.
pub trait Surroundings: Send + Sync {
    fn make(&self, order: &StartOrder) -> Result<Surrounded, StartError>;
}

impl<F> Surroundings for F
where
    F: Fn(&StartOrder) -> Result<Surrounded, StartError> + Send + Sync,
{
    fn make(&self, order: &StartOrder) -> Result<Surrounded, StartError> {
        self(order)
    }
}

/// Whether the settings of a role, as its program's adapter reads them, leave the program's own prompts off.
pub type PromptsOff = fn(Option<&str>) -> bool;

pub use program_ports::Program;

/// Everything one body stands on.
#[derive(Clone)]
pub struct Equipment {
    pub program: Arc<dyn Program>,
    /// The same program's adapter for an agent in a container, where ctxloom's own program and tools are not: its command names none of
    /// them. None: the program's own is used there too.
    pub in_box: Option<Arc<dyn Program>>,
    /// How the program is fed in its terminal: a different object of the same program's adapter.
    pub wake: Arc<dyn TerminalWake>,
    pub launcher: Arc<dyn RunnerLauncher>,
    pub ending: Arc<dyn Ending>,
    pub surroundings: Arc<dyn Surroundings>,
    pub record: Arc<dyn RunRecord>,
    pub moments: Arc<dyn Moments>,
    /// Runs what the record tells, which is asynchronous, from the body's own threads.
    pub runtime: tokio::runtime::Handle,
    pub env: ChildEnv,
    pub prompts_off: PromptsOff,
    /// What the program's adapter knows of its conversations: how a launch goes on with a turn that was cut.
    pub conversations: Arc<dyn Conversations>,
}

impl fmt::Debug for Equipment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Equipment")
            .field("program", &self.program.name())
            .field("env", &self.env)
            .finish_non_exhaustive()
    }
}
