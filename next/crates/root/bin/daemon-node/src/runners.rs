//! The host's part of the reactor `runner-processes`: a runner is `ctxloom-next session-runner SESSION RUN DIRECTORY` in a process of its
//! own, started beside the daemon where its placement puts it (a scope of its own, so that ending the daemon's ends no runner), and ended
//! by what it wrote beside its lock and by what was started. The key is in the file the daemon wrote for the run, whose path the runner
//! is given: it is in no argument and no variable. The login comes by the names that the program's adapter allows, as the spawner has them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use file_system::Fs;
use session_app::{RunnerStart, Runners};
use worker_host::{FileLocks, HostEnding, Places, RunnerSpawner};
use worker_ports::{Ending as _, Moment, Moments, NoMoments, Process, RunnerLock as _};

use crate::held;

/// Reached when a runner is to be started, its key made: a scenario kills or holds the daemon here.
pub const STARTING: Moment = Moment::new("runner-starting");
/// Reached when the runner was started and nothing is known of it yet: a scenario kills or holds the daemon here.
pub const STARTED: Moment = Moment::new("runner-started");

/// What a process that does not go is given to go before it is ended by force.
const GRACE: Duration = Duration::from_secs(5);

/// Starts and ends the runners of this machine. What it holds is the processes that it started and that have not exited, by their runs:
/// the one that holds a process does everything with it.
pub struct HostRunners {
    spawner: RunnerSpawner,
    places: Places,
    fs: Arc<dyn Fs>,
    started: Arc<Mutex<HashMap<String, Process>>>,
    moments: Arc<dyn Moments>,
}

impl HostRunners {
    /// `spawner` starts `ctxloom-next` itself, with the environment and the placement the daemon chose.
    pub fn new(places: Places, fs: Arc<dyn Fs>, spawner: RunnerSpawner) -> HostRunners {
        HostRunners {
            spawner,
            places,
            fs,
            started: Arc::default(),
            moments: Arc::new(NoMoments),
        }
    }

    /// The same, naming its moments to `moments` (a test's seam).
    #[must_use]
    pub fn with_moments(mut self, moments: Arc<dyn Moments>) -> HostRunners {
        self.moments = moments;
        self
    }

    fn locks(&self) -> FileLocks {
        FileLocks::new(self.places.clone(), Arc::clone(&self.fs))
    }
}

impl Runners for HostRunners {
    fn start(&self, start: &RunnerStart, exited: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.moments.reached(STARTING);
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
        if start.until > 0 {
            args.push("--until".to_owned());
            args.push(start.until.to_string());
        }
        if start.settles {
            args.push("--settle".to_owned());
        }
        let spawned = self
            .spawner
            .spawn_with(&worker, &args)
            .map_err(|e| e.to_string())?;
        self.moments.reached(STARTED);
        // The process is known by its number and its start time, never by its number alone.
        if let Ok(who) = HostEnding::new(Arc::clone(&self.fs)).identify(spawned.pid()) {
            self.started
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(start.run.clone(), who);
        }
        // A thread that waits for the exit, as the spawner's own does: what the daemon has to do when the process is gone is done then.
        let (started, run) = (Arc::clone(&self.started), start.run.clone());
        std::thread::spawn(move || {
            let _ = spawned.wait();
            started
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&run);
            exited();
        });
        Ok(())
    }

    fn runner_log(&self, session: &str) -> Option<String> {
        self.places
            .runner_log(&held::place_of(session))
            .ok()
            .map(|log| log.display().to_string())
    }

    /// By what the holder of the lock wrote of itself (believed only with the lock held and in the boot it was written in, and only for
    /// the process that has that number and start time), and by what was started for the run. It returns when they are gone, which takes the
    /// time that a process is given to go.
    fn end(&self, session: &str, run: &str) -> Result<bool, String> {
        let worker = held::place_of(session);
        let holder = held::holder(&*self.fs, &self.places, &worker);
        let made_a_store = self
            .places
            .run_store(&worker, run)
            .is_ok_and(|file| self.fs.exists(&file).unwrap_or(false));
        let came = made_a_store || holder.as_ref().is_some_and(|h| h.run == run);
        let mut who: Vec<Process> = Vec::new();
        if let Some(holder) = holder {
            let held_now = self.locks().is_held(&worker).unwrap_or(false);
            if held_now && holder.boot == held::boot_of(&*self.fs) {
                who.push(holder.who);
            }
        }
        if let Some(started) = self
            .started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run)
        {
            if !who.iter().any(|p| p.pid == started.pid) {
                who.push(started.clone());
            }
        }
        // Each process is given its time to go, and the answer comes when they are gone: the caller is a thread meant for it.
        let mut failed = Vec::new();
        for process in who {
            if let Err(e) = HostEnding::new(Arc::clone(&self.fs)).end(&process, GRACE) {
                failed.push(e.to_string());
            }
        }
        if failed.is_empty() {
            Ok(came)
        } else {
            Err(failed.join("; "))
        }
    }

    fn lock_is_free(&self, session: &str) -> bool {
        self.locks()
            .is_held(&held::place_of(session))
            .is_ok_and(|held| !held)
    }

    fn runner_took_lock(&self, session: &str, run: &str) -> bool {
        held::holder(&*self.fs, &self.places, &held::place_of(session))
            .is_some_and(|h| h.run == run)
    }

    fn forget_stale_record(&self, session: &str, run: &str) {
        let worker = held::place_of(session);
        let names_run =
            held::holder(&*self.fs, &self.places, &worker).is_some_and(|h| h.run == run);
        if names_run && self.lock_is_free(session) {
            if let Ok(file) = self.places.runner_process(&worker) {
                let _ = self.fs.remove_file(&file);
            }
        }
    }

    /// A lock file that is not there says nothing of a runner: it is not taken for a runner that is gone.
    fn wait_until_free(&self, session: &str) -> bool {
        let worker = held::place_of(session);
        let there = self
            .places
            .runner_lock(&worker)
            .is_ok_and(|file| self.fs.exists(&file).unwrap_or(false));
        there && self.locks().wait_until_free(&worker).is_ok()
    }
}
