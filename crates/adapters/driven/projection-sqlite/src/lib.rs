//! A projector's own SQLite database: [`Projection`] as ONE file per projector
//! (`<dir>/<name>.db`), written through sea-query and run through sqlx.
//!
//! - **One writer.** The file's connection lives on a thread of its own, with a
//!   current-thread runtime; every call is a message to it and a wait, so calls
//!   are serialised, and a caller on any thread (an async worker included)
//!   neither nests a runtime nor needs one. A call blocks: the folds that make
//!   it run on the blocking side.
//! - **One transaction per commit.** The documents of a [`Commit`] and the mark
//!   of the stream it folded move together; a crash leaves both or neither.
//! - **Derived data.** The file records the [`Shape`] it was made for. A file
//!   made for another shape is CLEARED (every table dropped and made again), so
//!   the projector refolds from the event store; a file that is not a SQLite
//!   database is set aside as `<name>.db.discarded-<n>` and a new one made.
//!   Nothing is upcast.
//! - The file is reached through the file-system seam (`Fs`): the directory is
//!   made, a set-aside file renamed and its real path asked there, so a test's
//!   projection lands under its own root.

mod schema;
mod statements;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

use file_system::Fs;
use projection_ports::{
    Adopted, Commit, Doc, Projection, ProjectionError, Query, Shape, Snapshot, StreamMark,
};

use worker::{Job, Opened};

/// A projector's database, open: the writer thread's handle.
pub struct SqliteProjection {
    jobs: Option<Sender<Job>>,
    worker: Option<JoinHandle<()>>,
    cleared: bool,
}

impl SqliteProjection {
    /// Open or make `<dir>/<name>.db` for `shape`: clear it when it was made
    /// for another shape, set it aside and make a new one when it is not a
    /// database.
    pub fn open(
        fs: &dyn Fs,
        dir: &Path,
        name: &str,
        shape: Shape,
    ) -> Result<SqliteProjection, ProjectionError> {
        fs.create_dir_all(dir, os::Mode::from_bits(0o700))
            .map_err(|e| unavailable(name, e))?;
        let file = dir.join(format!("{name}.db"));
        let real = fs.real_path(&file).map_err(|e| unavailable(name, e))?;
        match Self::started(name, &real, shape) {
            Ok(projection) => Ok(projection),
            Err(Opened::Unreadable(why)) => {
                set_aside(fs, &file).map_err(|e| unavailable(name, e))?;
                Self::started(name, &real, shape)
                    .map(|mut projection| {
                        projection.cleared = true;
                        projection
                    })
                    .map_err(|failed| failed.into_error(name, &why))
            }
            Err(failed) => Err(failed.into_error(name, "")),
        }
    }

    fn started(name: &str, file: &Path, shape: Shape) -> Result<SqliteProjection, Opened> {
        let (jobs, inbox) = channel();
        let (opened, hear) = channel();
        let worker = worker::spawn(name.to_string(), file.to_path_buf(), shape, opened, inbox);
        let cleared = match hear.recv() {
            Ok(Ok(cleared)) => cleared,
            Ok(Err(failed)) => {
                let _ = worker.join();
                return Err(failed);
            }
            Err(_) => {
                let _ = worker.join();
                return Err(Opened::Failed(
                    "the writer ended before it opened".to_string(),
                ));
            }
        };
        Ok(SqliteProjection {
            jobs: Some(jobs),
            worker: Some(worker),
            cleared,
        })
    }

    fn call<T>(
        &self,
        name_of: &str,
        job: impl FnOnce(Sender<Result<T, ProjectionError>>) -> Job,
    ) -> Result<T, ProjectionError> {
        let (reply, answer) = channel();
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job(reply)).is_ok());
        if !sent {
            return Err(unavailable(name_of, "the writer has ended"));
        }
        answer
            .recv()
            .unwrap_or_else(|_| Err(unavailable(name_of, "the writer ended mid-call")))
    }
}

impl Projection for SqliteProjection {
    fn load(&self) -> Result<Snapshot, ProjectionError> {
        self.call("", Job::Load)
    }

    fn marks(&self) -> Result<Vec<StreamMark>, ProjectionError> {
        self.call("", Job::Marks)
    }

    fn commit(&self, commit: Commit) -> Result<(), ProjectionError> {
        self.call("", |reply| Job::Commit(commit, reply))
    }

    fn query(&self, query: &Query) -> Result<Vec<Doc>, ProjectionError> {
        self.call("", |reply| Job::Query(query.clone(), reply))
    }

    fn adopt(&self, store: &[u8]) -> Result<Adopted, ProjectionError> {
        self.call("", |reply| Job::Adopt(store.to_vec(), reply))
    }

    fn clear(&self) -> Result<(), ProjectionError> {
        self.call("", Job::Clear)
    }

    fn was_cleared(&self) -> bool {
        self.cleared
    }
}

impl Drop for SqliteProjection {
    /// Close the connection before the file is touched again: a reopen, a
    /// rename or a removal after a drop finds it released.
    fn drop(&mut self) {
        if let Some(jobs) = self.jobs.take() {
            let _ = jobs.send(Job::Stop);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// `why` as the projection named `name` being unavailable.
pub(crate) fn unavailable(name: &str, why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Unavailable {
        projection: name.to_string(),
        ext_err_txt: why.to_string(),
    }
}

/// `file` and its write-ahead companions renamed out of the way, to the first
/// `.discarded-<n>` not taken.
fn set_aside(fs: &dyn Fs, file: &Path) -> std::io::Result<()> {
    let named = |suffix: &str| PathBuf::from(format!("{}{suffix}", file.display()));
    let mut n = 1;
    while fs.exists(&named(&format!(".discarded-{n}")))? {
        n += 1;
    }
    fs.rename(file, &named(&format!(".discarded-{n}")))?;
    for companion in ["-wal", "-shm"] {
        let path = named(companion);
        if fs.exists(&path)? {
            fs.remove_file(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
