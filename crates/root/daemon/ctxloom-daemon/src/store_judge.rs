//! The hidden verb `ctxloom store judge`: whether this build can open the store under the home,
//! asked without opening it, backing it up or changing it, and without starting a daemon
//! ([`ctxloom_store_sqlite::Stores::generation`]: the store is judged where it lies, and, when
//! that does not say it is current, on a copy). `just install` asks it before it moves a store of
//! the previous generation aside, so the install and the daemon's own refusal use one judgment.
//!
//! It says one line on stdout: `absent`, `current` or `previous <level>`. A store it could not
//! judge is a failure, said in words, with the exit code of a failed command. Like `store export`
//! it is no command of the command line's: it is not in the help.

use std::path::PathBuf;
use std::sync::Arc;

use ctxloom_store_sqlite::{Generation, StoreOpenError, Stores};
use file_system::{Fs, Os};
use process_env::EnvSnapshot;

/// The verb's one subcommand, after [`crate::STORE_VERB`]: `ctxloom store judge`.
pub const JUDGE_WORD: &str = "judge";

/// The store under `env`'s ctxloom home, as this build sees it: see the module.
pub fn judge_store(env: &EnvSnapshot) -> Result<Generation, StoreOpenError> {
    let host = os::host();
    let fs: Arc<dyn Fs> = match env.cwd().and_then(|cwd| Os::new(host.clone(), &cwd)) {
        Ok(fs) => Arc::new(fs),
        Err(why) => Arc::new(Os::without_cwd(host, why)),
    };
    let home: PathBuf =
        ctxloom_compose::daemon::daemon_home(env).ok_or_else(|| StoreOpenError::Files {
            path: String::new(),
            detail: "there is no ctxloom home to judge".to_string(),
        })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| StoreOpenError::Files {
            path: home.display().to_string(),
            detail: error.to_string(),
        })?;
    runtime.block_on(Stores::new(fs, home).generation())
}

/// The line the verb says of `generation`.
pub fn said(generation: Generation) -> String {
    match generation {
        Generation::Absent => "absent".to_string(),
        Generation::Current => "current".to_string(),
        Generation::Previous { level } => format!("previous {level}"),
    }
}

#[cfg(test)]
#[path = "store_judge.test.rs"]
mod tests;
