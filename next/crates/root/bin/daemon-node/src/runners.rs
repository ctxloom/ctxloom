//! The host's part of the reactor `runner-processes`: a runner is `ctxloom-next session-runner SESSION RUN DIRECTORY` in a process of its
//! own, started beside the daemon where its placement puts it (a scope of its own, so that ending the daemon's ends no runner), and ended
//! by what it wrote beside its lock. The key is in the file the daemon wrote for the run, which the runner reads: it is in no argument and
//! no variable. The login comes by the names that the program's adapter allows, as the spawner has them.

use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use session_app::{RunnerStart, Runners};
use worker_host::{HostEnding, Places, RunnerSpawner};
use worker_ports::{Ending as _, RunnerLock as _};

use crate::held;

/// What a process that does not go is given to go before it is ended by force.
const GRACE: Duration = Duration::from_secs(5);

/// Starts and ends the runners of this machine.
pub struct HostRunners {
    spawner: RunnerSpawner,
    places: Places,
    fs: Arc<dyn Fs>,
}

impl HostRunners {
    /// `spawner` starts `ctxloom-next` itself, with the environment and the placement the daemon chose.
    pub fn new(places: Places, fs: Arc<dyn Fs>, spawner: RunnerSpawner) -> HostRunners {
        HostRunners {
            spawner,
            places,
            fs,
        }
    }
}

impl Runners for HostRunners {
    fn start(&self, start: &RunnerStart, exited: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        let worker = held::place_of(&start.session);
        let directory = if start.directory.is_empty() {
            self.places
                .worker_dir(&worker)
                .map_err(|e| e.to_string())?
                .display()
                .to_string()
        } else {
            start.directory.clone()
        };
        let mut args = vec![
            "session-runner".to_owned(),
            start.session.clone(),
            start.run.clone(),
            directory,
            "--record".to_owned(),
            start.record.clone(),
            "--child".to_owned(),
        ];
        if start.settles {
            args.push("--settle".to_owned());
        }
        // The process is the daemon's child until it exits: the spawner reaps it, so that no zombie stays behind.
        let spawned = self
            .spawner
            .spawn_with(&worker, &args)
            .map_err(|e| e.to_string())?;
        // A thread that waits for the exit, as the spawner's own does: what the daemon has to do when the process is gone is done then.
        std::thread::spawn(move || {
            let _ = spawned.wait();
            exited();
        });
        Ok(())
    }

    fn wait_until_free(&self, session: &str) -> bool {
        worker_host::FileLocks::new(self.places.clone(), Arc::clone(&self.fs))
            .wait_until_free(&held::place_of(session))
            .is_ok()
    }

    /// By what the holder of the lock wrote of itself, and only for the process that has that number and start time. It begins and
    /// returns: ending takes the time that the process is given to go.
    fn end(&self, session: &str, _run: &str) {
        let worker = held::place_of(session);
        let Some((who, _)) = held::holder(&*self.fs, &self.places, &worker) else {
            return;
        };
        let fs = Arc::clone(&self.fs);
        // A thread of its own: the process is given its time to go, and nothing behind this waits for it.
        std::thread::spawn(move || {
            let _ = HostEnding::new(fs).end(&who, GRACE);
        });
    }
}
