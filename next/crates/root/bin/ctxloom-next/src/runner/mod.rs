//! The runner as a program: `ctxloom-next session-runner SESSION RUN DIRECTORY`, started by the daemon or by the person's own command for a terminal.

mod aside;
mod body_hooks;
mod boxed;
mod brought;
mod door;
mod earlier_run;
mod guide;
mod host;
pub mod one_off_end;
pub mod own_end;
pub(crate) mod record;
#[allow(
    dead_code,
    reason = "the daemon's half of a one-off request calls `serve`; nothing in this program does yet"
)]
mod run_door;
#[allow(
    dead_code,
    reason = "the daemon's half of a one-off request calls `serve`; nothing in this program does yet"
)]
mod run_life;
mod say;
mod surroundings;
mod take_over;

pub use aside::set_aside;
pub use host::Host;
#[allow(
    unused_imports,
    reason = "the daemon's half of a one-off request calls `serve`; nothing in this program does yet"
)]
pub use run_life::{serve, Done, Params, StartRefused, Unanswered, ASK_WAIT};

use std::collections::BTreeMap;

use worker_ports::WorkerName;

use crate::seams::Seams;

/// More for the environment of the agent of `worker`: nothing in the real program; a test home names itself, and its stand-in agent
/// is told which worker it is.
pub fn agent_env(seams: &Seams, worker: &WorkerName) -> BTreeMap<String, String> {
    let mut env = seams.agent_env.clone();
    if !env.is_empty() {
        env.insert("STAND_IN_ID".to_owned(), worker.to_string());
        #[cfg(feature = "test-support")]
        crate::programs::tell_stand_in(&mut env, worker);
    }
    env
}
