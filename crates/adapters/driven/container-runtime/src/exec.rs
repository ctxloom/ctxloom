//! The ONE module of this crate that spawns a process (containment gate G10):
//! a command line goes through here or it does not run.

use std::path::Path;
use std::time::Duration;

use process_env::EnvSnapshot;
use run_within::{run_within, Spec, Within};

/// Run `bin args` in `env`, bounded: whether it exited 0 within `answer_within`.
/// A program that never answers is killed with everything it started, not
/// waited on; `drain_grace` is how long an answered one's output is waited for.
pub(crate) fn answers(
    bin: &Path,
    args: &[&str],
    env: &EnvSnapshot,
    answer_within: Duration,
    drain_grace: Duration,
) -> bool {
    let spec = Spec::new(bin).args(args).envs(env.vars());
    let within = Within::new(answer_within).drain_grace(drain_grace);
    run_within(&spec, &within)
        .ok()
        .and_then(|outcome| outcome.status)
        .is_some_and(|status| status.success())
}
