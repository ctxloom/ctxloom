use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::mpsc;
use std::sync::Arc;

use engine_ports::DATA_DIR_VARIABLE;
use file_system::{Fs, Open};
use os::process::{spawn_detached, Detach, Stream};
use os::Mode;
use process_env::EnvSnapshot;
use scope_systemd::scope::{said, unit_name, Reach, RUNTIME_DIR_VARIABLE};
use scope_systemd::settings::Settings;
use worker_ports::{RunId, WorkerName};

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

/// Starts `ctxloom-next runner <worker> <run>` as a process that outlives whoever started it: in a session of
/// its own, with no descriptor of the starter's but its output, which is a file of the worker's folder (`runner.log`,
/// appended to). In a systemd user scope of its own where a user manager answers and the settings allow, so that
/// ending the daemon's scope ends no runner; as it is where none does, and the log says why.
///
/// The runner is the starter's child until it exits: a thread of the starter waits for it, so that it is reaped
/// when it exits and no zombie stays behind. If the starter is gone first, init reaps it.
pub struct RunnerSpawner {
    places: Places,
    fs: Arc<dyn Fs>,
    program: PathBuf,
    settings: Settings,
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
    /// and what is `pass`ed are given on; `settings` say whether a scope is wanted.
    pub fn new(
        places: Places,
        fs: Arc<dyn Fs>,
        program: PathBuf,
        settings: Settings,
        env: EnvSnapshot,
    ) -> RunnerSpawner {
        RunnerSpawner {
            places,
            fs,
            program,
            settings,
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
        let dir = self.places.worker_dir(worker)?;
        self.places.make_dir(&*self.fs, &dir)?;
        let log = self.places.runner_log(worker)?;
        let mut out = self
            .fs
            .open(&log, Open::Append(Mode::PRIVATE_FILE))
            .map_err(|e| HostError::files(&log, &e))?;
        let err = out.try_clone().map_err(|e| HostError::files(&log, &e))?;

        let program = self.program.display().to_string();
        let args = ["runner", worker.as_str(), run.as_str()].map(String::from);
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

        let (program, args) = match self.scope(&mut out, &mut env) {
            Some(reach) => reach.daemon(&unit_name("runner"), &program, &args),
            None => (program, args.to_vec()),
        };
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

    /// The scope to start in, if one is wanted and there is one; why not, said in the log.
    fn scope(&self, log: &mut std::fs::File, env: &mut Vec<(OsString, OsString)>) -> Option<Reach> {
        if !self.settings.daemon_scope {
            return None;
        }
        match Reach::on_host(&*self.fs, &self.env) {
            Ok(reach) => {
                if !env.iter().any(|(name, _)| name == RUNTIME_DIR_VARIABLE) {
                    env.push((
                        RUNTIME_DIR_VARIABLE.into(),
                        reach.runtime_dir().as_os_str().to_os_string(),
                    ));
                }
                Some(reach)
            }
            Err(uncapped) => {
                let _ = writeln!(log, "{}", said(&uncapped));
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "spawn.test.rs"]
mod tests;
