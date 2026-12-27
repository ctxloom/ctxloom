//! The end of the program's runtime. Dropping a runtime waits for every blocking thread, and the daemon holds some for as long as
//! an agent runs: one for each runner's process and one for each runner's lock, each blocked in the system until that process ends.
//! At the end of the daemon they are not waited for; the process exits and the system lets go of what they wait on.

use std::time::Duration;

/// How long the tasks that are not blocking are given to end, after which the runtime is left and the process may exit.
pub const GRACE: Duration = Duration::from_secs(2);

/// Ends the runtime without waiting for its blocking threads.
pub fn end(runtime: tokio::runtime::Runtime, grace: Duration) {
    runtime.shutdown_timeout(grace);
}

#[cfg(test)]
#[path = "runtime_end.test.rs"]
mod tests;
