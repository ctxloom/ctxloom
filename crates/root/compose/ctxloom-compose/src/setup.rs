//! The setup commands (S12) wired: the cache, the doctor's files and the
//! scaffold over the process's filesystem, and the use cases over them.

use std::sync::Arc;

use auth_application::Auth;
use config_files::ConfigFilesFs;
use content_fs::UserFilesFs;
use doctor_checks::{BrokerFindings, Doctor, GitIdentity, Sibling};

use crate::daemon::broker_pin::{self, Found};

use crate::{LibError, ProcessEnv, Wiring};

/// The identity git commits with in the directory ctxloom was run in, asked
/// of git as a session home's is (`oneshot::identity_git`: her environment,
/// her `HOME`), never read from a `.gitconfig` in ctxloom's home.
struct GitIdentityIn {
    git: worktree_git::Git,
    dir: std::path::PathBuf,
}

impl GitIdentity for GitIdentityIn {
    fn is_known(&self) -> bool {
        let user = self.git.user(&self.dir);
        !user.name.is_empty() && !user.email.is_empty()
    }
}

/// What doctor says of the broker's sibling: `found`, what the sibling at
/// `path` is, against the pinned `version`.
pub(crate) fn sibling_of_found(path: &std::path::Path, found: Found, version: &str) -> Sibling {
    let path = path.display().to_string();
    match found {
        Found::Missing => Sibling::Missing { path },
        Found::Unreadable(why) => Sibling::Unreadable { path, why },
        Found::Version { found } => Sibling::Version {
            path,
            found,
            expected: version.to_string(),
        },
        Found::Altered { found, expected } => Sibling::Altered {
            path,
            found,
            expected,
        },
        Found::Sound => Sibling::Sound {
            path,
            version: version.to_string(),
        },
    }
}

/// What doctor finds of the supervisor's broker: whether the home config
/// runs one, and the nats-server beside the running executable.
fn broker_findings(fs: &Arc<dyn file_system::Fs>, home: &std::path::Path) -> BrokerFindings {
    let on = crate::daemon::home_config(fs, home).is_ok_and(|config| config.broker_on());
    let path = broker_pin::sibling_of(&std::env::current_exe().unwrap_or_default());
    let found = broker_pin::inspect(
        fs.as_ref(),
        &path,
        broker_pin::pinned_version(),
        broker_pin::pinned_binary_sha256(),
    );
    BrokerFindings {
        on,
        sibling: sibling_of_found(&path, found, broker_pin::pinned_version()),
    }
}

/// The setup use cases, built together.
pub struct SetupUseCases {
    pub auth: Auth,
    pub doctor: Doctor,
}

impl SetupUseCases {
    /// The use cases of the binary stamped `version` (doctor reports it).
    pub fn build(wiring: &Wiring, version: &str) -> Result<SetupUseCases, LibError> {
        let fs = wiring.fs();
        let home = wiring.home().to_path_buf();
        let (around, app) = wiring.locate();
        let user = Arc::new(UserFilesFs::new(Arc::clone(&fs)));
        let binaries = wiring.path_search();
        let config = ConfigFilesFs::new(Arc::clone(&fs), app, &home);
        let doctor = Doctor::new(
            Arc::new(config),
            user.clone(),
            Arc::new(binaries),
            Arc::new(GitIdentityIn {
                git: crate::oneshot::identity_git(wiring),
                dir: around.cwd.clone(),
            }),
            Auth::new(
                Arc::new(ProcessEnv::from_snapshot(wiring.env())),
                crate::library_build::declared_engines(),
            ),
            // Her own HOME for her files, never ctxloom's home.
            wiring.env().home().and_then(std::ffi::OsStr::to_str),
            version,
        )
        // An entry running this binary, by its file name, is ctxloom's too
        // (owner ruling 163).
        .calling(&crate::program::running().name)
        // The project's worktrees ctxloom did not create (j001300), every
        // project's scratch checkouts being ctxloom's.
        .reporting_worktrees(Arc::new(worktree_git::GitForeignWorktrees::new(
            Arc::clone(&fs),
            home.clone(),
            Arc::clone(wiring.env()),
        )))
        // What each agent's engine cannot carry, as the library reports it.
        .reporting_losses({
            let library = crate::library_build::build(wiring)?;
            Box::new(move || {
                library
                    .agents_losses(&client_args::Flags::default())
                    .result
                    .unwrap_or_default()
            })
        })
        // The agents whose run would be refused as planned (smoke
        // 2026-11-19: a profile including a bundle that is gone).
        .reporting_unresolved({
            let library = crate::library_build::build(wiring)?;
            Box::new(move || {
                library
                    .agents_unresolved(&client_args::Flags::default())
                    .result
                    .unwrap_or_default()
            })
        })
        // The distilled forms that no longer match their sources (S51).
        .reporting_stale_distilled({
            let library = crate::library_build::build(wiring)?;
            Box::new(move || {
                library
                    .stale_distilled(&client_args::Flags::default())
                    .result
                    .unwrap_or_default()
            })
        })
        // The enabled registered companions, each asked through the
        // library's one probe (OD-8), as a session's assembly asks them.
        .reporting_companions({
            let library = crate::library_build::build(wiring)?;
            Box::new(move || library.companion_inits(&client_args::Flags::default()))
        })
        // The supervisor's broker: the nats-server beside this executable
        // exists, is the pinned version and is the pinned file.
        .reporting_broker({
            let fs = Arc::clone(&fs);
            let home = home.clone();
            Box::new(move || broker_findings(&fs, &home))
        })
        // The opencode binary is the version the plugins are written
        // against, as a launch says it.
        // The command is the engine block's, as a launch reads it.
        .reporting_engine_version({
            let library = crate::library_build::build(wiring)?;
            Box::new(move || {
                let command = library
                    .engine_show(&client_args::Flags::default(), engine_opencode::NAME)
                    .result
                    .map(|row| row.command.value)
                    .unwrap_or_default();
                let version = crate::library_build::opencode_version();
                doctor_checks::EngineVersionFindings {
                    engine: engine_opencode::NAME.to_string(),
                    pinned: engine_opencode::pinned_version(),
                    found: version(&command),
                }
            })
        })
        // This home's holds (s4-Q14, H4), judged as this binary's commands
        // flush them: by its own stamp (a test's under test-support).
        .reporting_holds(
            Arc::new(fact_spool::Spool::at_home(Arc::clone(&fs), &home)),
            crate::daemon::own_stamp(wiring.env(), version),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
        );
        Ok(SetupUseCases {
            auth: Auth::new(
                Arc::new(ProcessEnv::from_snapshot(wiring.env())),
                crate::library_build::declared_engines(),
            ),
            doctor,
        })
    }
}

#[cfg(test)]
#[path = "setup.test.rs"]
mod tests;
