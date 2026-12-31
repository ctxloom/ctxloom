use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::mpsc;
use std::sync::Arc;

use file_system::{Fs, Open};
use os::process::{spawn_detached, Detach, Stream};
use os::Mode;
use process_env::EnvSnapshot;
use worker_ports::{RunId, WorkerName};

use crate::places::DATA_DIR_VARIABLE;
use crate::{HostError, Places};

/// The variables of the starter that a runner is given, and no others: what finds a program, a home and a user
/// session bus. Whatever else a runner needs is named with [`RunnerSpawner::pass`].
const KEPT: &[&str] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
]
.as_slice();

/// A command as it is to be started.
#[derive(Debug, PartialEq, Eq)]
pub struct Placed {
    pub program: String,
    pub args: Vec<String>,
    /// Variables the runner is given where the starter's own has none of that name (the runtime directory a user manager
    /// is reached through).
    pub env_unless_set: Vec<(OsString, OsString)>,
}

impl Placed {
    /// `program` and `args` as they are, with nothing added.
    pub fn as_is(program: &str, args: &[String]) -> Placed {
        Placed {
            program: program.to_string(),
            args: args.to_vec(),
            env_unless_set: Vec::new(),
        }
    }
}

/// Where a runner is placed on this host, as the composition root knows it (a user scope of the process manager, where
/// one answers): this crate names no process manager.
pub trait Placement: Send + Sync {
    /// `program` and `args` as the runner is to be started. Why it is not placed, where it was asked to be, is said in
    /// `log`, the runner's own.
    fn place(&self, program: &str, args: &[String], log: &mut dyn Write) -> Placed;
}

/// No placement: the runner is started as it is.
pub struct InPlace;

impl Placement for InPlace {
    fn place(&self, program: &str, args: &[String], _log: &mut dyn Write) -> Placed {
        Placed::as_is(program, args)
    }
}

/// Starts `ctxloom-next runner <worker> <run>` as a process that outlives whoever started it: in a session of
/// its own, with no descriptor of the starter's but its output, which is a file of the worker's folder (`runner.log`,
/// appended to). Where its [`Placement`] puts it (in a user scope of its own, so that ending the daemon's
/// scope ends no runner), else as it is, and the log says why.
///
/// The runner is the starter's child until it exits: a thread of the starter waits for it, so that it is reaped
/// when it exits and no zombie stays behind. If the starter is gone first, init reaps it.
pub struct RunnerSpawner {
    places: Places,
    fs: Arc<dyn Fs>,
    program: PathBuf,
    placement: Arc<dyn Placement>,
    env: EnvSnapshot,
    passed: Vec<String>,
}

/// A runner that was started.
#[derive(Debug)]
pub struct Spawned {
    pid: u32,
    exit: mpsc::Receiver<io::Result<ExitStatus>>,
}

impl Spawned {
    /// The process id of what was started, which is the runner itself, or the scope's program that runs it.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Waits for the runner to exit and says how. Not for a daemon that does not mean to wait: it may drop this.
    pub fn wait(self) -> io::Result<ExitStatus> {
        self.exit
            .recv()
            .unwrap_or_else(|_| Err(io::Error::other("nothing waited for the runner")))
    }
}

impl RunnerSpawner {
    /// `program` is the path of `ctxloom-next` itself; `env` is the starter's environment, from which `KEPT`
    /// and what is `pass`ed are given on; `placement` says where it is put.
    pub fn new(
        places: Places,
        fs: Arc<dyn Fs>,
        program: PathBuf,
        placement: Arc<dyn Placement>,
        env: EnvSnapshot,
    ) -> RunnerSpawner {
        RunnerSpawner {
            places,
            fs,
            program,
            placement,
            env,
            passed: Vec::new(),
        }
    }

    /// Gives the runner this variable of the starter's too (when the starter has it).
    pub fn pass(mut self, name: &str) -> RunnerSpawner {
        self.passed.push(name.to_owned());
        self
    }

    pub fn spawn(&self, worker: &WorkerName, run: &RunId) -> Result<Spawned, HostError> {
        let args = ["runner", worker.as_str(), run.as_str()].map(String::from);
        self.spawn_with(worker, &args)
    }

    /// The same for another command of the program: `ctxloom-next` is started with `args`, in the folder of `worker`, with its log.
    pub fn spawn_with(&self, worker: &WorkerName, args: &[String]) -> Result<Spawned, HostError> {
        let dir = self.places.worker_dir(worker)?;
        self.places.make_dir(&*self.fs, &dir)?;
        let log = self.places.runner_log(worker)?;
        let mut out = self
            .fs
            .open(&log, Open::Append(Mode::PRIVATE_FILE))
            .map_err(|e| HostError::files(&log, &e))?;
        let err = out.try_clone().map_err(|e| HostError::files(&log, &e))?;

        let program = self.program.display().to_string();
        let mut env: Vec<(OsString, OsString)> = KEPT
            .iter()
            .map(|name| name.to_string())
            .chain(self.passed.iter().cloned())
            .filter_map(|name| {
                let value = self.env.non_empty(&name)?.to_os_string();
                Some((OsString::from(name), value))
            })
            .collect();
        env.push((DATA_DIR_VARIABLE.into(), self.places.root().into()));

        let placed = self.placement.place(&program, args, &mut out);
        for (name, value) in placed.env_unless_set {
            if !env.iter().any(|(set, _)| *set == name) {
                env.push((name, value));
            }
        }
        let (program, args) = (placed.program, placed.args);
        // The user bus of systemd is found by its runtime directory.
        env.sort();
        env.dedup_by(|a, b| a.0 == b.0);

        let mut detach = Detach::new(&program);
        detach
            .args(&args)
            .env_clear()
            .envs(env)
            .current_dir(&dir)
            .stdout(Stream::File(out))
            .stderr(Stream::File(err));
        let mut process = spawn_detached(detach).map_err(|e| HostError::Spawn {
            program: program.clone(),
            ext_err_txt: e.to_string(),
        })?;
        let pid = process.id();
        let (tx, exit) = mpsc::channel();
        std::thread::Builder::new()
            .name(format!("reap-runner-{pid}"))
            .spawn(move || {
                // The receiver may be gone: nobody wants to know, and the process is reaped all the same.
                let _ = tx.send(process.wait());
            })
            .map_err(|e| HostError::Spawn {
                program,
                ext_err_txt: e.to_string(),
            })?;
        Ok(Spawned { pid, exit })
    }
}

#[cfg(test)]
#[path = "spawn.test.rs"]
mod tests;
