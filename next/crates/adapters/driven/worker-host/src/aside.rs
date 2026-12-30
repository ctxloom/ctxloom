//! A run record that cannot be read is moved beside where it lay, as it is, under a name that no earlier one has, with what SQLite keeps
//! beside it. One implementation for the person's command and for the daemon's reactor. Nothing is deleted, nothing is overwritten, and
//! never while a runner holds the worker's lock.

use std::path::{Path, PathBuf};

use file_system::Fs;
use worker_ports::{RunnerLock as _, Taken, WorkerName};

use crate::{FileLocks, Places};

/// What SQLite keeps beside a store in WAL, which goes with it.
pub const COMPANIONS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Where a record was moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// What came of setting a file aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aside {
    /// Moved now.
    Moved(Moved),
    /// The file is not there, and an earlier try had moved it: where it lies.
    Already { to: PathBuf },
}

/// Why it was not moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAside {
    /// A runner of the worker holds its lock: what runs holds its record.
    InUse,
    /// The file is not there, and none lies aside.
    NotThere,
    Failed(String),
}

fn with(path: &Path, extra: &str) -> PathBuf {
    let mut with = path.to_path_buf().into_os_string();
    with.push(extra);
    PathBuf::from(with)
}

/// The name that `file` is set aside under: its own name, `.set-aside-` and the first number that no file of the folder, with or without
/// its companions, has taken. Not ending in `.db`, so that no run of the worker is read from it.
pub fn free_name(fs: &dyn Fs, file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    (1_u32..)
        .map(|n| file.with_file_name(format!("{name}.set-aside-{n}")))
        .find(|candidate| {
            let taken = |extra: &str| fs.exists(&with(candidate, extra)).unwrap_or(true);
            !taken("") && COMPANIONS.iter().all(|c| !taken(c))
        })
        .expect("a number is free")
}

/// The latest place where an earlier try set `file` aside, if one did.
pub fn lies_aside(fs: &dyn Fs, file: &Path) -> Option<PathBuf> {
    let name = file.file_name()?.to_string_lossy().into_owned();
    (1_u32..)
        .map(|n| file.with_file_name(format!("{name}.set-aside-{n}")))
        .take_while(|candidate| fs.exists(candidate).unwrap_or(false))
        .last()
}

/// Moves `file` and its companions beside where they lay, without replacing anything.
pub fn move_aside(fs: &dyn Fs, file: &Path) -> Result<Moved, String> {
    let to = free_name(fs, file);
    fs.rename_noreplace(file, &to).map_err(|e| e.to_string())?;
    for extra in COMPANIONS {
        let (from, onto) = (with(file, extra), with(&to, extra));
        if fs.exists(&from).unwrap_or(false) {
            fs.rename_noreplace(&from, &onto)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(Moved {
        from: file.to_path_buf(),
        to,
    })
}

/// Sets aside the one file that the caller names, for `worker`: the lock of the worker is taken for the move (a run that starts meanwhile
/// finds it held), the file is moved if it is there, and one that is gone and lies aside already says where.
pub fn set_file_aside(
    shared: &std::sync::Arc<dyn Fs>,
    places: &Places,
    worker: &WorkerName,
    file: &Path,
) -> Result<Aside, NotAside> {
    let locks = FileLocks::new(places.clone(), std::sync::Arc::clone(shared));
    let _held = match locks.take(worker) {
        Ok(held) => held,
        Err(Taken::ByAnother { .. }) => return Err(NotAside::InUse),
        Err(other) => return Err(NotAside::Failed(format!("{other:?}"))),
    };
    let fs: &dyn Fs = shared.as_ref();
    match fs.exists(file) {
        Ok(true) => move_aside(fs, file)
            .map(Aside::Moved)
            .map_err(NotAside::Failed),
        Ok(false) => lies_aside(fs, file)
            .map(|to| Aside::Already { to })
            .ok_or(NotAside::NotThere),
        Err(e) => Err(NotAside::Failed(e.to_string())),
    }
}

/// A function of the worker and the file, that sets the file aside.
pub type SetsAside = std::sync::Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>;

/// What the daemon's reactor calls: the worker and the file, and where the file lies now, or why it could not be moved (a word that the
/// person reads, and can ask again after).
pub fn setter(fs: std::sync::Arc<dyn Fs>, places: Places) -> SetsAside {
    std::sync::Arc::new(move |worker: &str, file: &str| {
        match set_file_aside(&fs, &places, &WorkerName::from(worker), Path::new(file)) {
            Ok(Aside::Moved(moved)) => Ok(moved.to.display().to_string()),
            Ok(Aside::Already { to }) => Ok(to.display().to_string()),
            Err(NotAside::InUse) => Err(format!(
                "a runner of {worker} holds its lock: end it, and ask again"
            )),
            Err(NotAside::NotThere) => Err(format!("{file} is not there, and none lies aside")),
            Err(NotAside::Failed(why)) => Err(why),
        }
    })
}

#[cfg(test)]
#[path = "aside.test.rs"]
mod tests;
