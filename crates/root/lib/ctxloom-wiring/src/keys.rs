//! The `key` noun mounted on the command line: a project's seal key moved to
//! and from a file by the user's daemon (ONE WRITER), which this process only
//! asks. Not available in the default `ctxloom` build for `key import
//! --replace`; that flag exists only in `ctxloom-purge`.

use std::io::Write;
use std::sync::Arc;

use clap::Command;
use cli_support::Exit;
use ctxloom_cli::{shaped, Call, Failure};

use crate::{Commands, Wiring};

/// The noun this owns.
pub const NOUN: &str = "key";

/// The nouns, shaped like the command line's own.
pub fn nouns() -> Vec<Command> {
    key_cli::nouns().into_iter().map(shaped).collect()
}

impl Commands {
    /// `key ...`: the user's daemon asked to move the project's key to or
    /// from the file named, which is resolved against the directory this
    /// command ran in.
    pub fn key(&mut self, call: &Call<'_>, out: &mut dyn Write) -> Result<Exit, Failure> {
        let wiring = Wiring::new(Arc::clone(&self.env))
            .map_err(|e| Failure::boxed(Box::new(e), Exit::FAILED))?;
        let caller = crate::daemon::child_caller(&wiring, &self.version)?;
        let cwd = self.env.cwd();
        key_cli::run(&caller, call, cwd.as_deref(), out)
    }
}
