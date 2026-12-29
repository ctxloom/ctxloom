//! The history of the home library, in git: ctxloom commits there and nowhere else. A project's library is the user's to commit, and so is
//! a home that is already under version control.

use std::path::Path;
use std::sync::Arc;

use file_system::Fs;
use library_vcs::{Kept, LibraryVcs};

use super::shape::Touch;

/// What is kept of a change that landed in the home library.
pub trait Versioned {
    /// `created`: the library was made by this change. Whether anything was committed is the history's to decide; a library that
    /// ctxloom did not make is left alone. `Err` is why the history could not be kept.
    fn made(
        &self,
        tree: &Path,
        created: bool,
        files: &[Touch],
        message: &str,
    ) -> Result<(), String>;
}

/// Git.
pub struct Git {
    vcs: LibraryVcs,
}

impl Git {
    pub fn new(fs: Arc<dyn Fs>, env: Arc<process_env::EnvSnapshot>) -> Git {
        Git {
            vcs: LibraryVcs::new(fs, env),
        }
    }
}

impl Versioned for Git {
    fn made(
        &self,
        tree: &Path,
        created: bool,
        files: &[Touch],
        message: &str,
    ) -> Result<(), String> {
        let said = |e: library_vcs::VcsError| crate::messages::say(&e);
        if created {
            return self.vcs.create_owned(tree).map(drop).map_err(said);
        }
        let kept: Vec<Kept> = files
            .iter()
            .map(|t| Kept {
                path: t.file.clone(),
                there: !t.after.is_empty(),
            })
            .collect();
        self.vcs
            .commit(tree, &kept, message)
            .map(drop)
            .map_err(said)
    }
}

/// No history: a test that is not about it.
#[cfg(test)]
pub struct NoHistory;

#[cfg(test)]
impl Versioned for NoHistory {
    fn made(&self, _: &Path, _: bool, _: &[Touch], _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "history.test.rs"]
mod tests;
