//! What the host makes for one agent before it starts: the worker's home (the program's adapter says its files), the record of
//! the run's door, and the place where a terminal agent listens. The agent is told where its door is by one variable, and the
//! file it names holds the door's key, for its owner alone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use door_grpc::RunningDoor;
use engine_claude::Claude;
use file_system::Fs;
use worker_host::{Places, WorkerHomes};
use worker_ports::{StartError, StartOrder};
use worker_runner::{Surrounded, Surroundings};

/// The variable by which the agent's own processes (the hook, the tools) find the runner's door.
pub const DOOR_VARIABLE: &str = "CTXLOOM_DOOR";

pub struct HostSurroundings {
    pub places: Places,
    pub fs: Arc<dyn Fs>,
    pub homes: WorkerHomes,
    pub engine: Arc<Claude>,
    pub door: Arc<RunningDoor>,
    /// The person's own home, for the link to their login in a worker with a terminal.
    pub user_home: PathBuf,
    /// More for the agent's environment, when a test names it.
    pub more: BTreeMap<String, String>,
    /// What the role brings besides its guidance, made from the library's files at the moment of the launch; none where the order has
    /// no library.
    pub brought: Option<super::brought::Brought>,
}

impl Surroundings for HostSurroundings {
    fn make(&self, order: &StartOrder) -> Result<Surrounded, StartError> {
        let failed = |e: &dyn std::fmt::Display| StartError::new(e.to_string());
        let surfaces = match &self.brought {
            Some(brought) => brought.surfaces().map_err(|e| failed(&e))?,
            None => engine_ports::LaunchSurfaces::default(),
        };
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
