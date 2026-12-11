//! The `store` verbs mounted on the command line: the user's store written by
//! the user's daemon (ONE WRITER), which this process only asks. A directory
//! named is resolved against the directory this command ran in.

use std::io::Write;
use std::sync::Arc;

use cli_support::Exit;
use ctxloom_cli::{Call, Failure};
use ctxloom_presentation::Speaker;
use process_env::EnvSnapshot;

use crate::Wiring;

/// `store ...`: the user's daemon asked to export the store, from any
/// directory (it is about no project).
pub(crate) fn run(
    env: &Arc<EnvSnapshot>,
    version: &str,
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let wiring =
        Wiring::new(Arc::clone(env)).map_err(|e| Failure::boxed(Box::new(e), Exit::FAILED))?;
    let caller = crate::daemon::anywhere_caller(&wiring, version);
    let cwd = env.cwd();
    store_cli::run(&caller, call, speaker, cwd.as_deref(), out)
}
