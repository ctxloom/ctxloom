//! What the host makes for one agent before it starts: the worker's home (the program's adapter says its files), the record of
//! the run's door, and the place where a terminal agent listens. The agent is told where its door is by one variable, and the
//! file it names holds the door's key, for its owner alone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use door_grpc::RunningDoor;
use file_system::Fs;
use worker_host::{Places, WorkerHomes};
use worker_ports::{StartError, StartOrder};
use worker_runner::{Surrounded, Surroundings};

/// The variable by which the agent's own processes (the hook, the tools) find the runner's door.
pub const DOOR_VARIABLE: &str = "CTXLOOM_DOOR";

/// The files of a worker's home that hold what the entries of servers and hooks hold, which can be a secret's value: the program reads
/// them at its start and nothing needs them after its run.
pub fn secret_files() -> &'static [&'static str] {
    crate::programs::chosen().secret_files()
}

/// Removes the files of `home` that can hold secrets: when the run has ended, and again at the next start before it writes its own,
/// so that a runner that was killed leaves them for no longer than that. A file that is not there is no matter.
pub fn clear_secret_files(fs: &dyn Fs, home: &std::path::Path) {
    for file in secret_files() {
        let _ = fs.remove_file(&home.join(file));
    }
}

/// What the reading of the start brings: nothing where the order has none. A reading that is not of the type that this host makes is a
/// start that does not happen: an agent must not run without the hooks, the denials and the servers that it was to have.
fn surfaces_of_read(
    read: Option<&worker_ports::Read>,
) -> Result<engine_ports::LaunchSurfaces, StartError> {
    let Some(read) = read else {
        return Ok(engine_ports::LaunchSurfaces::default());
    };
    let brought = read
        .0
        .downcast_ref::<super::brought::Brought>()
        .ok_or_else(|| {
            StartError::new("the reading of the start is not one that this host can use".to_owned())
        })?;
    brought.surfaces().map_err(StartError::new)
}

pub struct HostSurroundings {
    pub places: Places,
    pub fs: Arc<dyn Fs>,
    pub homes: WorkerHomes,
    pub engine: Arc<dyn engine_ports::Engine>,
    pub door: Arc<RunningDoor>,
    /// The person's own home, for the link to their login in a worker with a terminal.
    pub user_home: PathBuf,
    /// More for the agent's environment, when a test names it.
    pub more: BTreeMap<String, String>,
}

impl Surroundings for HostSurroundings {
    fn make(&self, order: &StartOrder) -> Result<Surrounded, StartError> {
        let failed = |e: &dyn std::fmt::Display| StartError::new(e.to_string());
        // What an earlier run left, perhaps killed before it could clear it, is not kept for this one.
        if let Ok(home) = self.places.worker_home(&order.worker) {
            clear_secret_files(&*self.fs, &home);
        }
        // What the role brings besides its guidance is what the start read and compared, which its order carries; none where the order
        // has no library.
        let surfaces = surfaces_of_read(order.read.as_ref())?;
        let made = self
            .homes
            .make_with(&*self.engine, order, &self.user_home, surfaces)
            .map_err(|e| failed(&e))?;
        let worker = self
            .places
            .worker_dir(&order.worker)
            .map_err(|e| failed(&e))?;
        let door_file = worker.join("door");
        self.door
            .write_record(&*self.fs, &door_file)
            .map_err(|e| failed(&e))?;
        let mut agent_env = self.more.clone();
        agent_env.insert(DOOR_VARIABLE.to_owned(), door_file.display().to_string());
        Ok(Surrounded {
            home: made.home,
            context_path: made.context_path,
            rendezvous: worker.join("messaging.sock"),
            agent_env,
        })
    }
}

#[cfg(test)]
#[path = "surroundings.test.rs"]
mod tests;
