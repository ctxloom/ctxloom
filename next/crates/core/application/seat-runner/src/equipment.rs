//! What the body is given by the program that composes it: the program's adapter, the launcher, the host's ending, the
//! record to tell, and the environment the agent draws its credentials from.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use engine_ports::{ChildEngine, Engine, RedactedEnv, RunnerLauncher, TerminalWake};
use seat_ports::{Ending, Moments, RunRecord, StartError, StartOrder};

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

/// What is made on this machine for one agent before it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// The seat's home: the folder the program takes as its configuration.
    pub home: PathBuf,
    /// Where the program was given its guidance.
    pub context_path: PathBuf,
    /// For a terminal seat: the path where the program listens for a message fed from outside, which it creates.
    pub rendezvous: PathBuf,
    /// The variables the agent is given beyond what the program's adapter passes: where its door is, and the like.
    /// Not secrets by themselves (a key stays in the file they name); they are not logged all the same.
    pub agent_env: BTreeMap<String, String>,
}

/// Done by the host: the seat's home (the adapter says its files), the record of the agent's door, the rendezvous.
pub trait Surroundings: Send + Sync {
    fn make(&self, order: &StartOrder) -> Result<Made, StartError>;
}

impl<F> Surroundings for F
where
    F: Fn(&StartOrder) -> Result<Made, StartError> + Send + Sync,
{
    fn make(&self, order: &StartOrder) -> Result<Made, StartError> {
        self(order)
    }
}

/// Whether the settings of a role, as its program's adapter reads them, leave the program's own prompts off.
pub type PromptsOff = fn(Option<&str>) -> bool;

/// Everything one body stands on. The adapter objects are one program's: `engine`, `child` and `wake` are the same
/// program (Claude's adapter is all three).
#[derive(Clone)]
pub struct Equipment {
    pub engine: Arc<dyn Engine>,
    pub child: Arc<dyn ChildEngine>,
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
}

impl fmt::Debug for Equipment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Equipment")
            .field("engine", &self.engine.name())
            .field("env", &self.env)
            .finish_non_exhaustive()
    }
}
