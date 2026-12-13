//! The `project key` verbs mounted on the command line: a project's seal key moved to
//! and from a file by the user's daemon (ONE WRITER), which this process only
//! asks. Not available in the default `ctxloom` build for `project key import
//! --replace`; that flag exists only in `ctxloom-purge`.

use std::io::Write;
use std::sync::Arc;

use cli_support::Exit;
use ctxloom_cli::{Call, Failure};
use ctxloom_presentation::Speaker;

use crate::{Commands, Wiring};

impl Commands {
    /// `project key ...`: the user's daemon asked to move the project's key to or
    /// from the file named, which is resolved against the directory this
    /// command ran in.
    pub fn key(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        // `import --replace` is shown in every build and run by the `purge` one alone: the
        // default build refuses it before a home is opened or the daemon is asked anything.
        #[cfg(not(feature = "purge"))]
        if let Some(refused) = key_cli::not_in_this_build(call) {
            return Err(refused);
        }
        let wiring = Wiring::new(Arc::clone(&self.env))
            .map_err(|e| Failure::boxed(Box::new(e), Exit::FAILED))?;
        let caller = crate::daemon::child_caller(&wiring, &self.version)?;
        let cwd = self.env.cwd();
        key_cli::run(&caller, call, speaker, cwd.as_deref(), out)
    }
}
