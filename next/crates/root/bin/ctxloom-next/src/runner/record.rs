//! What the runner of a run and the daemon share of a run's record: whether it opens, how a held event is sent again, and the runner's log.

use std::io::Write as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::SignedDuration;
use angzarr_store_sqlite::connect;
use angzarr_store_sqlite::sqlx::{self, Connection as _};
use file_system::{Fs, Kind, Open};
use os::Mode;
use std::sync::Arc;
use worker_host::Places;
use worker_ports::WorkerName;

use super::host::failed;
use crate::error::{boxed, Failure, NextError};

/// What a store that does not open is, for the person: damaged, which is the one thing that setting aside answers, or any other
/// failure (a lock that is held, a right that is missing, a full disk), which passes or is mended where it is and is never
/// answered by moving the record away. The store tells them apart itself (`StoreError::Damaged`).
pub(super) fn cannot_open(
    worker: &WorkerName,
    file: &Path,
    what: &str,
    e: angzarr_embedded::StoreError,
) -> Failure {
    match e {
        angzarr_embedded::StoreError::Damaged { .. } => boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem: e.to_string(),
        }),
        other => failed(what, other),
    }
}

/// SQLite's primary result codes for a file that is malformed (`SQLITE_CORRUPT`) and one that is no database at all (`SQLITE_NOTADB`).
const CORRUPT: u64 = 11;

const NOT_A_DATABASE: u64 = 26;

/// Whether the record at `file` can be opened, reading only: nothing is written to it, or moved. No file is no fault. The store's
/// first read, of its schema, is where a file that is no database shows.
pub async fn check(fs: &dyn Fs, worker: &WorkerName, file: &Path) -> Result<(), Failure> {
    if !fs.exists(file).unwrap_or(false) {
        return Ok(());
    }
    let mut one = connect::reading(file, &connect::Settings::default())
        .await
        .map_err(|e| cannot_open(worker, file, "the run's record", e))?;
    // The schema is read first (a file that is no database shows there), then every page of the file is looked at: a record with one
    // bad page inside reads as one with no events otherwise, and the run could never be settled or set aside. `quick_check` reads each
    // page once and does not look up each index entry in its table: the cost is that of reading the file.
    let read = match sqlx::query("SELECT count(*) FROM sqlite_master")
        .fetch_one(&mut one)
        .await
    {
        Ok(_) => sqlx::query_scalar::<_, String>("PRAGMA quick_check(1)")
            .fetch_all(&mut one)
            .await
            .map(|lines| lines.into_iter().find(|line| line != "ok")),
        Err(e) => Err(e),
    };
    let _ = one.close().await;
    match read {
        Ok(None) => Ok(()),
        Ok(Some(problem)) => Err(boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem,
        })),
        Err(e) => {
            let code = e
                .as_database_error()
                .and_then(|d| d.code())
                .and_then(|c| c.parse::<u64>().ok())
                .map(|c| c & 0xff);
            match code {
                Some(CORRUPT | NOT_A_DATABASE) => Err(boxed(NextError::RunRecordDamaged {
                    worker: worker.to_string(),
                    file: file.display().to_string(),
                    problem: e.to_string(),
                })),
                _ => Err(failed("the run's record", e)),
            }
        }
    }
}

/// How long angzarr waits before it sends again an event that is held because its target is away: 1 s, each wait 1.6 times the one
/// before, at most 3 s (angzarr's own curve reaches 120 s). The invariant: a runner or a daemon that comes back is sent what waited
/// for it within about 3 s, however long it was away, and nothing of ours wakes it or polls. [inferred] The value; the daemon's
/// `Settings` and the runner's [`Parts`] both carry it, and both are given this one.
pub fn held_retry() -> Backoff {
    Backoff {
        initial: SignedDuration::from_secs(1),
        multiplier: 1.6,
        max: SignedDuration::from_secs(3),
        jitter: 0.2,
    }
}

/// The log of one run, beside its store (RUN-TERMINAL-005): what the runner has to say of its own work. It is written to a person's
/// terminal never: she could do nothing about it, and the agent works on without the daemon. A log that cannot be opened or written is
/// dropped for good, and costs nothing but the log; it holds nothing up `[inferred]`. Nothing that is a secret is said here: the lines
/// are angzarr's reports and the runner's own words about the daemon, the run and its files.
pub struct RunLog {
    fs: Arc<dyn Fs>,
    /// Where the log is, or `None` when the run's name cannot be a file's.
    file: Option<std::path::PathBuf>,
    places: Places,
    state: Mutex<Opened>,
    /// When each report of angzarr was last written: angzarr tells a held event again with every try, about every 3 seconds while the
    /// daemon is away, and that is one line for a minute. It is the log's own, and goes with it.
    noted: Mutex<std::collections::HashMap<String, std::time::Instant>>,
    quiet: std::time::Duration,
}

/// How long a report of angzarr that was written is not written again. `[inferred]`: angzarr's report of the end of a hold cannot be
/// told (the alerts leave it out), so the repeat is judged by the time.
const QUIET: std::time::Duration = std::time::Duration::from_secs(60);

enum Opened {
    /// Not yet written: the file is made with the first line, so a run that says nothing leaves none.
    Not,
    Open(std::fs::File),
    /// Could not be opened or written: every line after is dropped.
    Dropped,
}

impl RunLog {
    /// As [`RunLog::of_run`], with the time in which a report is not written again.
    #[cfg(test)]
    pub fn quiet_for(self: Arc<Self>, quiet: std::time::Duration) -> Arc<Self> {
        let mut log = Arc::try_unwrap(self).ok().expect("the only holder");
        log.quiet = quiet;
        Arc::new(log)
    }

    pub fn of_run(fs: &Arc<dyn Fs>, places: &Places, worker: &WorkerName, run: &str) -> Arc<Self> {
        Arc::new(RunLog {
            fs: Arc::clone(fs),
            file: places.run_log(worker, run).ok(),
            state: Mutex::new(Opened::Not),
            places: places.clone(),
            noted: Mutex::new(std::collections::HashMap::new()),
            quiet: QUIET,
        })
    }

    /// What the person is told after the end if the log could not be written: one plain sentence, and nothing else is said of it.
    pub fn unwritten(&self) -> Option<String> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        matches!(*state, Opened::Dropped).then(|| {
            let file = self
                .file
                .as_ref()
                .map_or_else(|| "its place".to_owned(), |f| f.display().to_string());
            format!("note: what ctxloom had to say of this run's connection could not be written to its log, {file}")
        })
    }

    /// One line, with its end; what cannot be written is dropped.
    pub fn say(&self, line: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, Opened::Not) {
            *state = self.open().map_or(Opened::Dropped, Opened::Open);
        }
        if let Opened::Open(file) = &mut *state {
            if file.write_all(format!("{line}\n").as_bytes()).is_err() {
                *state = Opened::Dropped;
            }
        }
    }

    fn open(&self) -> Option<std::fs::File> {
        let file = self.file.as_ref()?;
        if let Some(dir) = file.parent() {
            self.places.make_dir(&*self.fs, dir).ok()?;
        }
        // The agent works in folders near this one: a link or a pipe put where the log goes would make ctxloom write into what the link names
        // or wait for a reader. Only a regular file, or none yet, is opened; a link is not followed. The look and the open are two calls
        // (`Fs` has no open that refuses a link), so a link put between them is followed once `[inferred]`, as `links.rs` says of its own.
        match self.fs.symlink_metadata(file) {
            Ok(meta) if meta.kind != Kind::File => return None,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        let opened = self.fs.open(file, Open::Append(Mode::PRIVATE_FILE)).ok()?;
        // What was opened is a regular file all the same.
        opened.metadata().ok()?.is_file().then_some(opened)
    }

    /// The sink for angzarr's reports of the run's application: each line, as "runner: ...".
    pub fn alert(self: &Arc<Self>) -> Arc<dyn Fn(&str) + Send + Sync> {
        let log = Arc::clone(self);
        Arc::new(move |line| {
            let now = std::time::Instant::now();
            let mut noted = log.noted.lock().unwrap_or_else(PoisonError::into_inner);
            let heard = noted
                .get(line)
                .is_some_and(|at| now.duration_since(*at) < log.quiet);
            if !heard {
                noted.insert(line.to_owned(), now);
                drop(noted);
                log.say(&format!("runner: {line}"));
            }
        })
    }

    /// Makes this the log that [`said`] writes to: one runner process serves one run at a time. [`CurrentLog`] ends it.
    pub fn current(self: &Arc<Self>) {
        *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(self));
    }
}

static CURRENT: Mutex<Option<Arc<RunLog>>> = Mutex::new(None);

/// When it is dropped, no run's log is the current one any more.
pub struct CurrentLog;

impl Drop for CurrentLog {
    fn drop(&mut self) {
        let log = CURRENT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // After the end of the run, one line: a log that cannot be written is not silent for ever.
        if let Some(sentence) = log.and_then(|log| log.unwritten()) {
            eprintln!("{sentence}");
        }
    }
}

/// What the runner has to say, from where no run's log is at hand (a function pointer that an adapter is lent): into the log of the run
/// that this process serves, and where none is, on the standard error, which is then the person's command's own.
pub fn said(line: &str) {
    let current = CURRENT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    match current {
        Some(log) => log.say(line),
        None => eprintln!("{line}"),
    }
}

#[cfg(test)]
#[path = "record.test.rs"]
mod tests;
