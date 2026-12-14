//! The carry of a store across a generation: a store the previous generation of ctxloom wrote
//! (the build that wrote it exported it, `ctxloom store export`) is rewritten and imported into a
//! fresh store of this build's, and the old store is kept beside it, never deleted.
//!
//! The adapter judges a store ([`crate::judge`]) and does the file work; what the rewrite does to
//! a record is the caller's, handed in as a [`Rewrite`] (the daemon composes `store-carry`'s,
//! which this driven adapter may not depend on).

use std::io::{BufRead as _, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use file_system::Open;
use os::Mode;
use serde_json::Value;

use crate::export::DESCRIPTORS;
use crate::{judge, CarryError, Generation, Stores, FILE_NAME};

/// The marker a scratch directory holds once its store is whole and verified: a stop after it
/// is finished by the next carry.
const COMPLETE: &str = "complete";

/// The new store's file name in a scratch directory (the copy judged there is named `JUDGED`).
/// The copy of the old store judged in a scratch directory.
const JUDGED: &str = "judged.db";

const WHOLE: &str = FILE_NAME;

/// The scratch directories' name prefix, beside the store.
const SCRATCH: &str = "carry-";

/// The files a store is: the database, and the log and shared memory beside it.
const SUFFIXES: [&str; 3] = ["", "-wal", "-shm"];

/// What a rewrite refuses a record with: its coded error's code and its words.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RewriteRefused {
    pub code: String,
    pub text: String,
}

/// One record of an export in, one out: how an old store's records become what this build reads.
pub type Rewrite = Arc<dyn Fn(&Value) -> Result<Value, RewriteRefused> + Send + Sync>;

/// How a backup is stamped: the text after `ctxloom.db.pre-<level>-`.
pub type Stamp = Arc<dyn Fn() -> String + Send + Sync>;

/// What a carry did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Carried {
    /// The old store, kept: `ctxloom.db.pre-<level>-<stamp>` beside the new one.
    pub kept: PathBuf,
    /// The pages the new store holds.
    pub pages: u64,
    /// Records an older version of the export format holds that this one cannot (dead letters of
    /// kinds the spec dropped), by their lines in the export: left in the kept store.
    pub left_out: Vec<u64>,
}

impl Stores {
    /// The same, an old store carried by `rewrite` when one is opened.
    pub fn with_carry(self, rewrite: Rewrite) -> Stores {
        Stores {
            carry: Some(rewrite),
            ..self
        }
    }

    /// The same, a kept store stamped as `stamp` says (the time, by default).
    pub fn with_stamp(self, stamp: Stamp) -> Stores {
        Stores {
            stamp: Some(stamp),
            ..self
        }
    }

    /// The level of a store of the previous generation, judged where it lies and, if that is not
    /// a verdict of current, on a copy that is removed again: `None` for a store that is current
    /// or absent. Nothing is changed.
    pub(crate) async fn previous_level(&self) -> Result<Option<u64>, CarryError> {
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
    async fn judged_copy(&self) -> Result<(PathBuf, Generation), CarryError> {
        let scratch = self
            .fs
            .make_temp_dir(&self.home, SCRATCH)
            .map_err(|error| files_failed(&self.home, &error))?;
        let copy = scratch.join(JUDGED);
        let judged = match self.copy_of_store(&self.path(), &copy) {
            Ok(()) => {
                let real = self
                    .fs
                    .real_path(&copy)
                    .map_err(|error| files_failed(&copy, &error));
                match real {
                    Ok(real) => judge(&real).await.map_err(CarryError::Probe),
                    Err(error) => Err(error),
                }
            }
            Err(error) => Err(CarryError::Files {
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

    /// Carry the store if it is of the previous generation: `None` for a store that is current
    /// or absent. Needs the export beside the store; refused, the store untouched, without it.
    /// A carry that stopped between its two renames is finished first.
    pub async fn carry(&self) -> Result<Option<Carried>, CarryError> {
        if !self.fs.exists(&self.home).unwrap_or(false) {
            return Ok(None);
        }
        if self.finished_scratch().is_none() && self.previous_level().await?.is_none() {
            return Ok(None);
        }
        let holders = self.holders();
        if !holders.is_empty() {
            return Err(CarryError::Held {
                path: self.path().display().to_string(),
                holders: holders.join(", "),
            });
        }
        let lock_path = self.home.join("carry.lock");
        let lock =
            file_lock::lock_within(&*self.fs, &lock_path, Duration::ZERO).map_err(|error| {
                CarryError::Held {
                    path: self.path().display().to_string(),
                    holders: error.to_string(),
                }
            })?;
        let carried = self.carry_locked().await;
        // The lock file goes while its lock is still held, so none is left beside the store.
        let _ = self.fs.remove_file(&lock_path);
        drop(lock);
        carried
    }

    /// The carry itself, with the carry lock held.
    async fn carry_locked(&self) -> Result<Option<Carried>, CarryError> {
        if let Some(done) = self.finished_scratch() {
            if !self.fs.exists(&self.path()).unwrap_or(false) {
                self.put_in_place(&done)?;
                return Ok(None);
            }
        }
        if !self.fs.exists(&self.path()).unwrap_or(false) {
            return Ok(None);
        }
        let (scratch, found) = self.judged_copy().await?;
        let Generation::Previous { level } = found else {
            let _ = self.fs.remove_dir_all(&scratch);
            return Ok(None);
        };
        let export = self.export_path();
        if !self.fs.exists(&export).unwrap_or(false) {
            let _ = self.fs.remove_dir_all(&scratch);
            return Err(CarryError::NoExport {
                path: export.display().to_string(),
                level,
            });
        }
        // From here an error leaves the scratch directory, for a reader of what went wrong.
        let carried = self.carried_into(&scratch, &export).await?;
        self.swap(&scratch, level, carried).map(Some)
    }

    /// A scratch directory holding a whole, verified store (its marker written): the state a
    /// carry that stopped between its two renames leaves.
    fn finished_scratch(&self) -> Option<PathBuf> {
        let entries = self.fs.read_dir(&self.home).ok()?;
        entries
            .into_iter()
            .filter(|entry| {
                entry
                    .name
                    .to_str()
                    .is_some_and(|name| name.starts_with(SCRATCH))
            })
            .map(|entry| self.home.join(&entry.name))
            .find(|dir| {
                self.fs.exists(&dir.join(COMPLETE)).unwrap_or(false)
                    && self.fs.exists(&dir.join(WHOLE)).unwrap_or(false)
            })
    }

    /// The new store in its place, and the scratch gone: the second rename of a carry.
    fn put_in_place(&self, scratch: &Path) -> Result<(), CarryError> {
        let live = self.path();
        self.fs
            .rename_noreplace(&scratch.join(WHOLE), &live)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::AlreadyExists => CarryError::Taken {
                    path: live.display().to_string(),
                },
                _ => files_failed(&live, &error),
            })?;
        let _ = self.fs.remove_dir_all(scratch);
        Ok(())
    }

    /// The export rewritten, checked, imported into a fresh store in `scratch`, and verified: the
    /// new store is whole and current there, the old one not yet touched.
    async fn carried_into(&self, scratch: &Path, export: &Path) -> Result<Imported, CarryError> {
        let rewrite = self.carry.as_ref().ok_or_else(|| CarryError::Unverified {
            detail: "no rewrite is configured".to_string(),
        })?;
        let carried_path = scratch.join("carried.jsonl");
        let pages = self.rewritten(export, &carried_path, rewrite)?;
        let pool = angzarr_store_transfer::descriptor_pool(&[DESCRIPTORS]).map_err(|error| {
            CarryError::Unverified {
                detail: error.to_string(),
            }
        })?;
        let open = |path: &Path| {
            self.fs
                .open(path, Open::Read)
                .map(BufReader::new)
                .map_err(|error| files_failed(path, &error))
        };
        angzarr_store_transfer::check(open(&carried_path)?, &pool).map_err(CarryError::Import)?;
        let fresh = scratch.join("fresh").join(FILE_NAME);
        let store = SqliteStore::over(
            self.opener
                .open_for_write(&fresh)
                .await
                .map_err(CarryError::Open)?,
        );
        let report = angzarr_store_transfer::import(&store, &pool, open(&carried_path)?).await;
        let closed = store.close().await;
        let report = report.map_err(CarryError::Import)?;
        closed.map_err(|error| CarryError::Unverified {
            detail: format!("{error:?}"),
        })?;
        if report.imported.pages != pages {
            return Err(CarryError::Unverified {
                detail: format!(
                    "the new store holds {} pages, the export {pages}",
                    report.imported.pages
                ),
            });
        }
        let real = self
            .fs
            .real_path(&fresh)
            .map_err(|error| files_failed(&fresh, &error))?;
        if judge(&real).await.map_err(CarryError::Probe)? != Generation::Current {
            return Err(CarryError::Unverified {
                detail: "the new store is not of this generation".to_string(),
            });
        }
        Ok(Imported {
            pages,
            left_out: report.left_out.iter().map(|left| left.line).collect(),
            fresh,
        })
    }

    /// `export` read a record at a time, each rewritten, to `carried`, new: how many page records
    /// it holds.
    fn rewritten(
        &self,
        export: &Path,
        carried: &Path,
        rewrite: &Rewrite,
    ) -> Result<u64, CarryError> {
        let input = self
            .fs
            .open(export, Open::Read)
            .map_err(|error| files_failed(export, &error))?;
        let output = self
            .fs
            .open(carried, Open::CreateNew(Mode::PRIVATE_FILE))
            .map_err(|error| files_failed(carried, &error))?;
        let mut output = BufWriter::new(output);
        let mut pages = 0;
        for (index, line) in BufReader::new(input).lines().enumerate() {
            let number = u64::try_from(index + 1).unwrap_or(u64::MAX);
            let line = line.map_err(|error| files_failed(export, &error))?;
            let record: Value =
                serde_json::from_str(&line).map_err(|error| CarryError::Unreadable {
                    line: number,
                    detail: error.to_string(),
                })?;
            let record = rewrite(&record).map_err(|refused| CarryError::Rewrite {
                line: number,
                code: refused.code,
                detail: refused.text,
            })?;
            if record.get("page").is_some() {
                pages += 1;
            }
            writeln!(output, "{record}").map_err(|error| files_failed(carried, &error))?;
        }
        output
            .flush()
            .map_err(|error| files_failed(carried, &error))?;
        Ok(pages)
    }

    /// The old store kept and the new one put in its place: two renames per file, never over a
    /// name, never a delete. The scratch directory is marked whole first, so a stop between the
    /// renames is finished by the next carry, and removed last.
    fn swap(&self, scratch: &Path, level: u64, imported: Imported) -> Result<Carried, CarryError> {
        let stamp = self.stamp.as_ref().map_or_else(utc_stamp, |stamp| stamp());
        let live = self.path();
        let moves: Vec<(PathBuf, PathBuf)> = SUFFIXES
            .iter()
            .map(|suffix| {
                let from = suffixed(&live, suffix);
                let kept = suffixed(&from, &format!(".pre-{level}-{stamp}"));
                (from, kept)
            })
            .filter(|(from, _)| self.fs.exists(from).unwrap_or(false))
            .collect();
        // Nothing is renamed while any name it would take is taken.
        for (_, kept) in &moves {
            if self.fs.exists(kept).unwrap_or(false) {
                return Err(CarryError::Taken {
                    path: kept.display().to_string(),
                });
            }
        }
        let fresh_dir = imported.fresh.parent().map(Path::to_path_buf);
        let whole = scratch.join(WHOLE);
        self.fs
            .rename_noreplace(&imported.fresh, &whole)
            .map_err(|error| files_failed(&whole, &error))?;
        let marker = scratch.join(COMPLETE);
        self.fs
            .open(&marker, Open::CreateNew(Mode::PRIVATE_FILE))
            .map_err(|error| files_failed(&marker, &error))?;
        for (from, kept) in &moves {
            self.fs
                .rename_noreplace(from, kept)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::AlreadyExists => CarryError::Taken {
                        path: kept.display().to_string(),
                    },
                    _ => files_failed(kept, &error),
                })?;
        }
        self.put_in_place(scratch)?;
        if let Some(dir) = fresh_dir {
            let _ = self.fs.remove_dir_all(&dir);
        }
        Ok(Carried {
            kept: suffixed(&live, &format!(".pre-{level}-{stamp}")),
            pages: imported.pages,
            left_out: imported.left_out,
        })
    }
}

/// The new store, made and verified in the scratch directory.
struct Imported {
    pages: u64,
    left_out: Vec<u64>,
    fresh: PathBuf,
}

/// `path` with `suffix` on its file name.
fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn files_failed(path: &Path, error: &std::io::Error) -> CarryError {
    CarryError::Files {
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}

/// The time, UTC, as `YYYYMMDDTHHMMSSZ`: how a kept store is stamped unless told.
fn utc_stamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let shifted = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
#[path = "carry.test.rs"]
mod tests;
