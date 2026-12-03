//! The container leg of a sweep: a lost run's containers removed by the
//! labels ctxloom put on them. Only containers carrying this home's label
//! and the run's are touched, and only with `rm -f`: no volume, image or
//! other container is ever removed.

use isolation_ports::{ContainerReleased, ContainerReleases};

use crate::exec::{self, EngineCommand};
use crate::runtimes::{HostRuntimes, Unavailable};

/// How long the engine has to list or remove.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

/// Removes the containers of a run, found on this machine's engine.
pub struct HostContainerReleases {
    runtimes: HostRuntimes,
    /// The ctxloom home, as the containers' `ctxloom.home` label has it.
    home: String,
}

impl HostContainerReleases {
    pub fn new(runtimes: HostRuntimes, home: &str) -> HostContainerReleases {
        HostContainerReleases {
            runtimes,
            home: home.to_string(),
        }
    }
}

/// What it says when the engine cannot be asked.
mod why {
    pub const UNREACHABLE: &str = "the container engine does not answer";
    pub const NOT_LISTED: &str = "the engine could not list the run's containers";
    pub const NOT_REMOVED: &str = "the engine could not remove the run's containers";
}

impl ContainerReleases for HostContainerReleases {
    fn release(&self, run: &str) -> ContainerReleased {
        let engine = match self.runtimes.rootless_engine() {
            Ok(engine) => engine,
            Err(Unavailable::NoneInstalled) => return ContainerReleased::Nothing,
            Err(_) => return ContainerReleased::Left(why::UNREACHABLE.to_string()),
        };
        let run_on = |command: &EngineCommand| {
            exec::run(
                &engine.program,
                command,
                &self.runtimes.env,
                DEADLINE,
                self.runtimes.drain_grace,
            )
        };
        let Some(listed) = run_on(&EngineCommand::ContainersOf {
            run,
            home: &self.home,
        })
        .filter(|ran| ran.success) else {
            return ContainerReleased::Left(why::NOT_LISTED.to_string());
        };
        let ids: Vec<&str> = listed.stdout.split_whitespace().collect();
        if ids.is_empty() {
            return ContainerReleased::Nothing;
        }
        match run_on(&EngineCommand::ContainersRemove(&ids)) {
            Some(ran) if ran.success => ContainerReleased::Removed,
            _ => ContainerReleased::Left(why::NOT_REMOVED.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "releases.test.rs"]
mod tests;
