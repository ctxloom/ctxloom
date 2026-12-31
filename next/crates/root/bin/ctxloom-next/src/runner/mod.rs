//! The runner as a program: `ctxloom-next runner WORKER RUN`, and the same in the person's own process for a terminal.

mod aside;
mod body_hooks;
mod brought;
mod door;
mod guidance;
mod host;
mod life;
mod notices;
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
pub(crate) mod store;
mod surroundings;
mod take_over;
mod text;
mod upgrade;

pub use aside::set_aside;
pub use host::Host;
pub use life::{run, Args};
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
        // The stand-in poses as Claude, whose adapter tells a program that waits out its limit by this variable: the test says which
        // kind of program it is posing as.
        #[cfg(feature = "test-support")]
        if let Some(home) = env.get(worker_test_support::TEST_HOME_VARIABLE) {
            let waits = worker_test_support::stand_in_waits_out_limit(
                std::path::Path::new(home),
                worker.as_str(),
            );
            env.insert(
                crate::programs::chosen()
                    .waits_out_limit_variable()
                    .to_owned(),
                if waits { "1" } else { "0" }.to_owned(),
            );
        }
    }
    env
}
