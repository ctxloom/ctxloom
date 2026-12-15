//! The guard against a throwaway project on the account's real store.
//!
//! A command whose project root is in a temporary location (`/tmp`, the
//! environment's temporary directory, an agent's scratchpad, which lives
//! under `/tmp`) while its data directory is the account's own
//! `<passwd home>/.ctxloom` registers that throwaway project, and its
//! sessions, in the real store. It happens when an agent's shell carries the
//! owner's `CTXLOOM_DATA_DIR` into a scratch project. Such a run is refused
//! with [`LibError::TempRootOnRealStore`], unless [`OVERRIDE_VARIABLE`] is
//! set non-empty. It is a variable only: a hook process takes no flag.
//!
//! The real store is the account database's home, never the environment's
//! HOME (as [`crate::daemon::refuse_real_home`], which guards a test harness
//! the same way). Where that lookup fails nothing is refused.
//!
//! Open: the client and the daemon resolve ctxloom's home by different rules
//! (one home resolver is the open task crafty-ambiance); this guard compares
//! the client's resolved home and moves to that resolver when it lands.

use std::path::{Path, PathBuf};

use file_system::Fs;
use process_env::EnvSnapshot;

use crate::error::LibError;

/// Set non-empty to let a temporary project root use the real store on
/// purpose.
pub const OVERRIDE_VARIABLE: &str = "CTXLOOM_ALLOW_TEMP_ROOT_ON_REAL_STORE";

/// The temporary locations of a unix host, besides the environment's own
/// temporary directory (they match nothing on a host without them).
const FIXED_BASES: [&str; 3] = ["/tmp", "/var/tmp", "/dev/shm"];

/// Refuse `root` run against `data_dir` when `root` is temporary and
/// `data_dir` is at or under the account's ctxloom home
/// (`account_home/.ctxloom`).
pub fn refuse(
    env: &EnvSnapshot,
    fs: &dyn Fs,
    account_home: Option<&Path>,
    data_dir: &Path,
    root: &Path,
) -> Result<(), LibError> {
    if env.non_empty(OVERRIDE_VARIABLE).is_some() {
        return Ok(());
    }
    let Some(account_home) = account_home else {
        return Ok(());
    };
    let real_store = account_home.join(config_files::APP_DIR_NAME);
    if !resolved(fs, data_dir).starts_with(resolved(fs, &real_store)) {
        return Ok(());
    }
    let root_at = resolved(fs, root);
    let temporary = FIXED_BASES
        .iter()
        .map(Path::new)
        .chain(std::iter::once(env.temp_dir()))
        .any(|base| root_at.starts_with(resolved(fs, base)));
    match temporary {
        true => Err(LibError::TempRootOnRealStore {
            root: root.display().to_string(),
            home: data_dir.display().to_string(),
        }),
        false => Ok(()),
    }
}

/// `path` with its symlinks resolved, so a link out of `/tmp` (or into it)
/// compares as what it is; as given where it cannot be resolved.
fn resolved(fs: &dyn Fs, path: &Path) -> PathBuf {
    fs.canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
#[path = "temp_root.test.rs"]
mod tests;
