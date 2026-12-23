//! `session_purge_age` and `session_transcript_retention`, read for the
//! daemon's destroy from the layered configuration:
//! the files, then the environment's overrides, as every other command reads
//! it.

use std::sync::Arc;

use client_args::Flags;
use ctxloom_ports::{ConfigFiles, Failure};
use daemon_application::IdlePeriods;
use library_application::load_config as load;
use reclaim_application::SweepConfig;

/// The configuration a sweep consults when `--older-than` is not given.
pub struct SweepSettings {
    files: Arc<dyn ConfigFiles + Send + Sync>,
    environ: Vec<(String, String)>,
}

impl SweepSettings {
    pub fn new(
        files: Arc<dyn ConfigFiles + Send + Sync>,
        environ: Vec<(String, String)>,
    ) -> SweepSettings {
        SweepSettings { files, environ }
    }
}

impl SweepConfig for SweepSettings {
    fn purge_age(&mut self) -> Result<Option<String>, Failure> {
        self.key("session_purge_age")
    }

    fn retention(&mut self) -> Result<Option<String>, Failure> {
        self.key("session_transcript_retention")
    }
}

impl SweepSettings {
    /// How long a session may sit quiet before the daemon closes it, as the
    /// layered configuration says (each unset key at its default). A value
    /// that is no period is refused by its key's name, as a configuration
    /// that cannot be read is by its cause: the daemon closes nothing on a
    /// guess.
    pub fn idle_periods(&self) -> Result<IdlePeriods, String> {
        let text = |key| self.key(key).map_err(|why| why.to_string());
        IdlePeriods::parse(
            text("session_idle_close")?.as_deref(),
            text("session_idle_close_orphan")?.as_deref(),
            text("session_idle_close_primary")?.as_deref(),
        )
        .map_err(|refused| refused.to_string())
    }
}

impl SweepSettings {
    /// How long a child that keeps failing is retried before it is given up, as the layered
    /// configuration says: unset is 24 hours, `off` none. A value that is no time, or is zero,
    /// is refused by its key's name: nothing is retried on a guess.
    pub fn give_up_after(&self) -> Result<Option<std::time::Duration>, String> {
        let text = self.key(daemon_application::GIVE_UP_KEY);
        daemon_application::parse_give_up(text.map_err(|why| why.to_string())?.as_deref())
            .map_err(|refused| refused.to_string())
    }
}

impl SweepSettings {
    /// The configuration's `key`, none where it is unset.
    fn key(&self, key: &str) -> Result<Option<String>, Failure> {
        // The notices the load raises belong to the commands that read the
        // whole configuration; a removal needs one key.
        let config = load(
            self.files.as_ref(),
            &self.environ,
            &Flags::default(),
            &crate::library_build::declared_engines(),
            &mut Vec::new(),
        )
        .map_err(|e| Box::new(e) as Failure)?;
        Ok(Some(config.text(key)).filter(|value| !value.is_empty()))
    }
}

#[cfg(test)]
#[path = "sweep_config.test.rs"]
mod tests;
