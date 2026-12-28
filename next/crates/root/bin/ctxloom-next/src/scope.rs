//! Where a runner is placed on this host: in a systemd user scope of its own, so that ending the daemon's scope ends no
//! runner. `worker-host` starts the process and names no process manager; this is what it is handed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;
use scope_systemd::scope::{said, unit_name, Reach, RUNTIME_DIR_VARIABLE};
use scope_systemd::settings::Settings as ScopeSettings;
use worker_host::{Placed, Placement};

/// A runner in a scope of its own where a user manager answers and the settings allow; as it is where none does.
pub struct SystemdScope {
    fs: Arc<dyn Fs>,
    env: EnvSnapshot,
    settings: ScopeSettings,
}

impl SystemdScope {
    /// `env` is the starter's environment, where the manager is looked for; `settings` say whether a scope is wanted.
    pub fn new(fs: Arc<dyn Fs>, env: EnvSnapshot, settings: ScopeSettings) -> SystemdScope {
        SystemdScope { fs, env, settings }
    }
}

impl Placement for SystemdScope {
    fn place(&self, program: &str, args: &[String], log: &mut dyn Write) -> Placed {
        if !self.settings.daemon_scope {
            return Placed::as_is(program, args);
        }
        match Reach::on_host(&*self.fs, &self.env) {
            Ok(reach) => {
                let (program, args) = reach.daemon(&unit_name("runner"), program, args);
                Placed {
                    program,
                    args,
                    env_unless_set: vec![(
                        RUNTIME_DIR_VARIABLE.into(),
                        reach.runtime_dir().as_os_str().to_os_string(),
                    )],
                }
            }
            Err(uncapped) => {
                let _ = writeln!(log, "{}", said(&uncapped));
                Placed::as_is(program, args)
            }
        }
    }
}

#[cfg(test)]
#[path = "scope.test.rs"]
mod tests;
