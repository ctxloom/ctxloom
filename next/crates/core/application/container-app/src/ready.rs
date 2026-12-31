//! What a start in a container needs to be there (ISO-WALL-003): the container runtime, the image of the agent's program, the program of
//! the proxy, the person's login. Everything that is missing is found and named together; nothing is built, fetched or made, and no
//! container or network is touched.

use container_ports::{ImageFacts, Runtime};
use container_rules::choose;

use crate::error::{boxed, AppError, Failure};
use crate::way_out::{proxy_image, WayFailure};
use crate::Containers;

/// What a start asks of the machine, in the words of the program it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    /// The agent's program, as a role names it: its image is the one built for it.
    pub program: String,
    /// The variable that holds the login, and whether the command's environment has it (and not what it holds).
    pub token: (String, bool),
}

/// The answer: what is there, and everything that is missing.
pub struct Readiness {
    /// The runtime that a start would use, when one can be used.
    pub runtime: Option<Runtime>,
    /// The program's image, when there is one.
    pub image: Option<ImageFacts>,
    /// Everything that is missing, each with what to do. Empty: a start may go on.
    pub lacks: Vec<Failure>,
    /// The image of the agent's program is missing: `container build --program` makes it.
    pub image_missing: bool,
    /// The proxy's program is missing or is not the pinned one: `container build --proxy` makes it.
    pub proxy_missing: bool,
}

impl Readiness {
    pub fn is_ready(&self) -> bool {
        self.lacks.is_empty()
    }
}

impl Containers {
    /// Looks at everything that `needs` names, and says all of what is missing.
    pub fn ready(&self, needs: &Needs) -> Readiness {
        let mut lacks: Vec<Failure> = Vec::new();
        let mut found = Readiness {
            runtime: None,
            image: None,
            lacks: Vec::new(),
            image_missing: false,
            proxy_missing: false,
        };
        match choose(&self.runtimes.installed()) {
            Err(refused) => lacks.push(boxed(refused)),
            // Docker is not a runtime of an agent: its settings for a proxy reach every box it makes.
            Ok(chosen) if chosen != Runtime::Podman => {
                lacks.push(boxed(AppError::AgentNeedsPodman {
                    runtime: chosen.name().to_owned(),
                }));
            }
            Ok(chosen) => {
                found.runtime = Some(chosen);
                let runtime = self.runtimes.open(chosen);
                match agent_image(&*runtime, &*self.way.images, &needs.program) {
                    Ok(Some(image)) => found.image = Some(image),
                    Ok(None) => {
                        found.image_missing = true;
                        lacks.push(boxed(AppError::NoAgentImage {
                            program: needs.program.clone(),
                            runtime: chosen.name().to_owned(),
                            command: format!(
                                "ctxloom-next container build --program {}",
                                needs.program
                            ),
                        }))
                    }
                    Err(failure) => lacks.push(failure),
                }
                match self.way.proxies.pick(self.way.settings.proxy.as_deref()) {
                    Err(unknown) => lacks.push(boxed(unknown)),
                    Ok(adapter) => match proxy_image(&*runtime, &*self.way.images, &*adapter) {
                        Ok(_) => {}
                        Err(WayFailure::Proxy(e)) => {
                            found.proxy_missing = matches!(
                                e,
                                container_ports::ProxyError::ProgramMissing { .. }
                                    | container_ports::ProxyError::ProgramDiffers { .. }
                            );
                            lacks.push(boxed(e));
                        }
                        Err(WayFailure::Runtime(e)) => lacks.push(boxed(e)),
                        Err(WayFailure::Rules(e)) => lacks.push(boxed(e)),
                        Err(WayFailure::App(e)) => lacks.push(boxed(e)),
                    },
                }
            }
        }
        if !needs.token.1 {
            lacks.push(boxed(AppError::NoToken {
                variable: needs.token.0.clone(),
                program: needs.program.clone(),
            }));
        }
        found.lacks = lacks;
        found
    }
}

/// The image that ctxloom built for `program` and recorded the id of, as the proxy's is: found by that id, and by no label or tag, which
/// anybody's image can carry. None when none is recorded, or the recorded one is gone.
fn agent_image(
    runtime: &dyn container_ports::ContainerRuntime,
    images: &dyn container_ports::RecordedImages,
    program: &str,
) -> Result<Option<ImageFacts>, Failure> {
    let Some(id) = images
        .recorded(runtime.runtime(), &crate::build::agent_key(program))
        .map_err(boxed)?
    else {
        return Ok(None);
    };
    runtime.image(&id).map_err(boxed)
}

#[cfg(test)]
#[path = "ready.test.rs"]
mod tests;
