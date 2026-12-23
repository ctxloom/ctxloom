//! The judgment of a store the previous generation of ctxloom wrote: this build cannot open it, so
//! it is refused before anything opens it ([`crate::StoreOpenError::PreviousGeneration`]). It is
//! judged on a copy, so the store itself is never opened, backed up or changed.

use std::path::PathBuf;

use crate::{judge, Generation, StoreOpenError, Stores};

/// The scratch directory's name prefix, beside the store.
const SCRATCH: &str = "judged-";

/// The copy of the store judged in a scratch directory.
const JUDGED: &str = "judged.db";

impl Stores {
    /// What the store under the home is to this build, asked without opening it, backing it up
    /// or changing it: [`Generation::Absent`] where there is no file, [`Generation::Previous`]
    /// with its level for a store of the previous generation, else [`Generation::Current`].
    pub async fn generation(&self) -> Result<Generation, StoreOpenError> {
        if !self.fs.exists(&self.path()).unwrap_or(false) {
            return Ok(Generation::Absent);
        }
        Ok(match self.previous_level().await? {
            Some(level) => Generation::Previous { level },
            None => Generation::Current,
        })
    }

    /// The level of a store of the previous generation, judged where it lies and, if that is not
    /// a verdict of current, on a copy that is removed again: `None` for a store that is current
    /// or absent. Nothing is changed.
    pub(crate) async fn previous_level(&self) -> Result<Option<u64>, StoreOpenError> {
        let live = self.path();
        if !self.fs.exists(&live).unwrap_or(false) {
            return Ok(None);
        }
        let real = self
            .fs
            .real_path(&live)
            .map_err(|error| files_failed(&live, &error))?;
        if let Ok(Generation::Current | Generation::Absent) =
            crate::generation::judge_immutable(&real).await
        {
            return Ok(None);
        }
        let (scratch, found) = self.judged_copy().await?;
        let _ = self.fs.remove_dir_all(&scratch);
        Ok(match found {
            Generation::Previous { level } => Some(level),
            _ => None,
        })
    }

    /// The store's file, log and shared memory copied to a scratch directory (the copy is read,
    /// never the store), and what the copy is to this build.
    async fn judged_copy(&self) -> Result<(PathBuf, Generation), StoreOpenError> {
        let scratch = self
            .fs
            .make_temp_dir(&self.home, SCRATCH)
            .map_err(|error| files_failed(&self.home, &error))?;
        let copy = scratch.join(JUDGED);
        let judged = match self.copy_of_store(&self.path(), &copy) {
            Ok(()) => match self.fs.real_path(&copy) {
                Ok(real) => judge(&real).await.map_err(StoreOpenError::Probe),
                Err(error) => Err(files_failed(&copy, &error)),
            },
            Err(error) => Err(StoreOpenError::Files {
                path: copy.display().to_string(),
                detail: error.to_string(),
            }),
        };
        match judged {
            Ok(found) => Ok((scratch, found)),
            Err(error) => {
                let _ = self.fs.remove_dir_all(&scratch);
                Err(error)
            }
        }
    }
}

fn files_failed(path: &std::path::Path, error: &std::io::Error) -> StoreOpenError {
    StoreOpenError::Files {
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}

#[cfg(test)]
#[path = "previous.test.rs"]
mod tests;
