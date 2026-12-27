//! What the host makes for one agent before it starts: the seat's home (the program's adapter says its files), the record of
//! the run's door, and the place where a terminal agent listens. The agent is told where its door is by one variable, and the
//! file it names holds the door's key, for its owner alone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use door_grpc::RunningDoor;
use engine_claude::Claude;
use file_system::Fs;
use seat_host::{Places, SeatHomes};
use seat_ports::{StartError, StartOrder};
use seat_runner::{Surrounded, Surroundings};

/// The variable by which the agent's own processes (the hook, the tools) find the runner's door.
pub const DOOR_VARIABLE: &str = "CTXLOOM_DOOR";

pub struct HostSurroundings {
    pub places: Places,
    pub fs: Arc<dyn Fs>,
    pub homes: SeatHomes,
    pub engine: Arc<Claude>,
    pub door: Arc<RunningDoor>,
    /// The person's own home, for the link to their login in a seat with a terminal.
    pub user_home: PathBuf,
    /// More for the agent's environment, when a test names it.
    pub more: BTreeMap<String, String>,
}

impl Surroundings for HostSurroundings {
    fn make(&self, order: &StartOrder) -> Result<Surrounded, StartError> {
        let failed = |e: &dyn std::fmt::Display| StartError::new(e.to_string());
        let made = self
            .homes
            .make(&*self.engine, order, &self.user_home)
            .map_err(|e| failed(&e))?;
        let seat = self.places.seat_dir(&order.seat).map_err(|e| failed(&e))?;
        let door_file = seat.join("door");
        self.door
            .write_record(&*self.fs, &door_file)
            .map_err(|e| failed(&e))?;
        let mut agent_env = self.more.clone();
        agent_env.insert(DOOR_VARIABLE.to_owned(), door_file.display().to_string());
        Ok(Surrounded {
            home: made.home,
            context_path: made.context_path,
            rendezvous: seat.join("messaging.sock"),
            agent_env,
        })
    }
}
