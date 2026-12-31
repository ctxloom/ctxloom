//! `container build`, and what a start needs of a container to be there (`ready`).
//!
//! **build**: the image for an agent's program, from the project's dev container (a Dockerfile, or the name of an image) when the
//! person trusts the project, else from the image that ctxloom brings; the program is laid on top of it. What the dev container asks
//! of the runtime, or would run, is not taken, and said. The program is tried in a closed box, and its version said. What a start
//! uses is the image's id.
//!
//! **The attack suite** (only with the feature `test-support`, so never in the program that people use): a closed network and a box on
//! it try what the wall must stop, against a service of the test's own on every address of the machine; the same attempts are made once
//! without the wall, where they must succeed, or the test proves nothing. A start does not try the wall: ctxloom's own tests do.
//!
//! Both clear first what an earlier command left that carries ctxloom's label and has no living owner, and nothing else.

mod build;
#[cfg(any(test, feature = "test-support"))]
mod check;
mod error;
mod leftovers;
mod ready;
#[cfg(test)]
mod stand_in;
mod way_out;

use std::sync::Arc;

use container_ports::{
    ContainerRuntime, MachineAddresses, Owners, ProjectFiles, Runtime, RuntimeFacts, Runtimes,
};
use container_rules::choose;

pub use build::{BaseSource, BuildReport, BuildRequest, BuiltImage, ImageProgram, OWN_BASE_TAG};
#[cfg(any(test, feature = "test-support"))]
pub use check::{CheckReport, RuntimeCheck, Tried, WayTried};
pub use container_rules::wall::{Attempt, Verdict};
pub use error::{boxed, diagnostic_samples, AppError, Failure, EN_US};
pub use leftovers::Cleared;
pub use ready::{Needs, Readiness};
#[cfg(any(test, feature = "test-support"))]
pub use way_out::WeakenedWay;
pub use way_out::{
    proxy_image, BuiltProxy, Way, WayFailure, WayPorts, WaySettings, WaySpec, PROXY_PORT,
};

/// The commands, over the ports that they need.
pub struct Containers {
    pub runtimes: Arc<dyn Runtimes>,
    pub owners: Arc<dyn Owners>,
    pub project: Arc<dyn ProjectFiles>,
    pub addresses: Arc<dyn MachineAddresses>,
    /// What the way out is made with.
    pub way: WayPorts,
}

impl Containers {
    /// Removes what an earlier request left that carries ctxloom's label and whose owner is gone, and nothing else: never what another
    /// living request made, nor what another data directory's owners did. A proxy's log is not kept (the record of a request that was
    /// killed goes with it).
    ///
    /// # Errors
    /// What the runtime says when it cannot list or remove.
    pub fn clear_leftovers(
        &self,
        runtime: &dyn ContainerRuntime,
    ) -> Result<Cleared, container_ports::RuntimeError> {
        leftovers::clear(runtime, &*self.owners, &mut |_| Ok(()))
    }

    /// The runtime that `asked` names, else the one that makes containers by the rules; a refusal says why.
    pub(crate) fn pick(
        &self,
        asked: Option<Runtime>,
    ) -> Result<Arc<dyn ContainerRuntime>, Failure> {
        let found = self.runtimes.installed();
        let usable: Vec<RuntimeFacts> = match asked {
            Some(runtime) => {
                let facts = found
                    .iter()
                    .find(|facts| facts.runtime == runtime)
                    .copied()
                    .ok_or_else(|| {
                        boxed(AppError::RuntimeNotInstalled {
                            runtime: runtime.name().to_owned(),
                        })
                    })?;
                vec![facts]
            }
            None => found,
        };
        let chosen = choose(&usable).map_err(boxed)?;
        Ok(self.runtimes.open(chosen))
    }
}
