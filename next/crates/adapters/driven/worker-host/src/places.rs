use std::path::{Path, PathBuf};

use file_system::{Fs, Perms};
use os::Mode;
use process_env::EnvSnapshot;
use tree_ports::valid_worker;
use worker_ports::WorkerName;

use crate::HostError;

/// The variable that names the data directory of this program: its own, not today's ctxloom's (`CTXLOOM_DATA_DIR`), which is
/// never read, not even as a fallback.
pub const DATA_DIR_VARIABLE: &str = "CTXLOOM_NEXT_DATA_DIR";

/// The data directory of the new program, under the home, while today's `~/.ctxloom` is another's.
pub const DEFAULT_DIR: &str = ".ctxloom-next";

/// The files of one program the supervisor keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFiles {
    /// Held by the program for its life (the supervisor hands it down as its standard input), free the moment it ends.
    pub lock: PathBuf,
    /// Its number and start time.
    pub record: PathBuf,
    /// Where its output goes.
    pub log: PathBuf,
}

/// Every path under the data directory, and the only place one is built. A directory that this makes is
/// `0700`; a file that holds a key is written `0600`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    root: PathBuf,
}

impl Places {
    /// The data directory at `root`, which must be absolute.
    pub fn at(root: impl Into<PathBuf>) -> Result<Places, HostError> {
        let root = root.into();
        match root.is_absolute() {
            true => Ok(Places { root }),
            false => Err(HostError::RelativeDataDir {
                path: root.display().to_string(),
            }),
        }
    }

    /// Where the data directory is: the setting, else `CTXLOOM_NEXT_DATA_DIR` (the directory itself), else [`DEFAULT_DIR`] under `HOME`. A variable that is set and empty is not set.
    ///
    /// [inferred] The account's home from the system's database is not asked when `HOME` is missing, as
    /// today's CLI (not its daemon) does not: a program with neither is told so.
    pub fn resolve(setting: Option<&Path>, env: &EnvSnapshot) -> Result<Places, HostError> {
        if let Some(path) = setting {
            return Places::at(path);
        }
        if let Some(path) = env.non_empty(DATA_DIR_VARIABLE) {
            return Places::at(PathBuf::from(path));
        }
        match env.home() {
            Some(home) => Places::at(Path::new(home).join(DEFAULT_DIR)),
            None => Err(HostError::NoDataDir),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The daemon's own files.
    pub fn daemon_dir(&self) -> PathBuf {
        self.root.join("daemon")
    }

    /// Where the daemon writes, for each run that lives, what its runner reads to find the runners' door and to be admitted at it
    /// (`runner_wire::DoorRecord`): one file for each run, for its owner alone.
    pub fn runner_doors_dir(&self) -> PathBuf {
        self.daemon_dir().join("runners")
    }

    /// Where the new core writes the records of its runs' doors (the key and the address of each): its own directory, apart from the old
    /// core's `runner_doors_dir`, whose daemon takes back every record that it does not know. The runner is given the path of its record.
    pub fn session_doors_dir(&self) -> PathBuf {
        self.daemon_dir().join("session-doors")
    }

    /// The record of one run's door: its address, its certificate and its key.
    pub fn run_door(&self, run: &str) -> PathBuf {
        self.runner_doors_dir().join(format!("{run}.door"))
    }

    /// Where the daemon says where it is, which certificate it shows and the key to show it: written when it serves,
    /// for its owner alone, and the way every client of the daemon finds it.
    pub fn daemon_record(&self) -> PathBuf {
        self.daemon_dir().join("daemon.door")
    }

    /// The folder of the supervisor and of the programs it keeps.
    pub fn supervisor_dir(&self) -> PathBuf {
        self.root.join("supervisor")
    }

    /// Held by the supervisor for as long as it lives.
    pub fn supervisor_lock(&self) -> PathBuf {
        self.supervisor_dir().join("supervisor.lock")
    }

    /// The supervisor's number and start time.
    pub fn supervisor_record(&self) -> PathBuf {
        self.supervisor_dir().join("supervisor.proc")
    }

    /// What the supervisor says on its output and its error output.
    pub fn supervisor_log(&self) -> PathBuf {
        self.supervisor_dir().join("supervisor.log")
    }

    /// Exists from the moment a stop on purpose is asked until the next supervisor starts.
    pub fn stop_mark(&self) -> PathBuf {
        self.supervisor_dir().join("stop")
    }

    /// The files of one program the supervisor keeps.
    pub fn kept(&self, name: &str) -> KeptFiles {
        let dir = self.supervisor_dir();
        KeptFiles {
            lock: dir.join(format!("{name}.lock")),
            record: dir.join(format!("{name}.proc")),
            log: dir.join(format!("{name}.log")),
        }
    }

    /// The worktrees of child workers: outside every repository.
    pub fn trees_dir(&self) -> PathBuf {
        self.root.join("trees")
    }

    pub fn workers_dir(&self) -> PathBuf {
        self.root.join("workers")
    }

    /// Everything of one worker: its lock, its log, its home.
    pub fn worker_dir(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        Ok(self.workers_dir().join(name(worker.as_str())?))
    }

    /// The file that is locked while the worker's runner lives.
    pub fn runner_lock(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        Ok(self.worker_dir(worker)?.join("runner.lock"))
    }

    /// Who holds the runner lock, written by the holder once it holds it: its number and start time, and the run it serves `[inferred]`.
    /// A holder that is gone leaves it; it is believed only with the lock held and the start time the same.
    pub fn runner_process(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        Ok(self.worker_dir(worker)?.join("runner.process"))
    }

    /// What the worker's runner says on its output and its error output: appended to over its runs.
    pub fn runner_log(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        Ok(self.worker_dir(worker)?.join("runner.log"))
    }

    /// The run stores of the worker: one file for each run, kept until the worker is removed.
    pub fn runs_dir(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        Ok(self.worker_dir(worker)?.join("runs"))
    }

    /// The store of one run of the worker: its stream alone, in a file of its own. The run's id is a name that can be a file's.
    pub fn run_store(&self, worker: &WorkerName, run: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .runs_dir(worker)?
            .join(format!("{}.db", run_name(run)?)))
    }

    /// What the run's runner has to say of its own work (RUN-TERMINAL-005): beside the run's store, named like it, and gone with it when
    /// the worker is removed `[inferred]`.
    pub fn run_log(&self, worker: &WorkerName, run: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .runs_dir(worker)?
            .join(format!("{}.log", run_name(run)?)))
    }

    /// Exists once everything that the run's runner was to tell its worker is told: the run's store is not opened again.
    pub fn run_reported(&self, worker: &WorkerName, run: &str) -> Result<PathBuf, HostError> {
        Ok(self
            .runs_dir(worker)?
            .join(format!("{}.reported", run_name(run)?)))
    }

    /// The configuration folder of the worker's agent program (Claude's `CLAUDE_CONFIG_DIR`).
    ///
    /// One home for all the sessions of a worker: a session after the first has the home of the first (`wren_2` that of `wren_1`), since the
    /// conversation that a typed clear began is in the home the program was started with, and the program resumes it only there.
    pub fn worker_home(&self, worker: &WorkerName) -> Result<PathBuf, HostError> {
        let first = match worker.as_str().rsplit_once('_') {
            Some((base, number))
                if !base.is_empty()
                    && number.parse::<u64>().is_ok_and(|n| n > 1)
                    && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                WorkerName::from(format!("{base}_1"))
            }
            _ => worker.clone(),
        };
        Ok(self.worker_dir(&first)?.join("home"))
    }

    /// Makes `dir` and every folder above it that is not there, each `0700`. Only under the data directory.
    pub fn make_dir(&self, fs: &dyn Fs, dir: &Path) -> Result<(), HostError> {
        self.inside(dir)?;
        fs.create_dir_all(dir, Mode::from_bits(0o700))
            .map_err(|e| HostError::files(dir, &e))
    }

    /// Writes a file that holds a key, `0600`, whole or not at all. Only under the data directory.
    pub fn write_private(&self, fs: &dyn Fs, file: &Path, bytes: &[u8]) -> Result<(), HostError> {
        self.inside(file)?;
        if let Some(dir) = file.parent() {
            self.make_dir(fs, dir)?;
        }
        fs.write_atomic(file, bytes, Perms::Exact(Mode::PRIVATE_FILE))
            .map_err(|e| HostError::files(file, &e))
    }

    fn inside(&self, path: &Path) -> Result<(), HostError> {
        let plain = path.starts_with(&self.root)
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
        match plain {
            true => Ok(()),
            false => Err(HostError::Outside {
                path: path.display().to_string(),
            }),
        }
    }
}

/// A run's id (`NAME.N`) as a file name: the parts are names, and no part is empty, so it is never a way out of its folder.
fn run_name(run: &str) -> Result<&str, HostError> {
    match !run.is_empty() && run.split('.').all(valid_worker) {
        true => Ok(run),
        false => Err(HostError::BadName {
            name: run.to_owned(),
        }),
    }
}

/// A name that can be one folder or file name: never a way out of its folder.
fn name(name: &str) -> Result<&str, HostError> {
    match valid_worker(name) {
        true => Ok(name),
        false => Err(HostError::BadName {
            name: name.to_owned(),
        }),
    }
}

#[cfg(test)]
#[path = "places.test.rs"]
mod tests;
