//! What a start in a container needs to be there (ISO-WALL-003): the container runtime, the image of the agent's program, the program of
//! the proxy, the person's login. Everything that is missing is found and named together; nothing is built, fetched or made, and no
//! container or network is touched.

use container_ports::{ImageFacts, Runtime, LABEL_IMAGE, LABEL_PROGRAM};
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
        };
        match choose(&self.runtimes.installed()) {
            Err(refused) => lacks.push(boxed(refused)),
            Ok(chosen) => {
                found.runtime = Some(chosen);
                let runtime = self.runtimes.open(chosen);
                match agent_image(&*runtime, &needs.program) {
                    Ok(Some(image)) => found.image = Some(image),
                    Ok(None) => lacks.push(boxed(AppError::NoAgentImage {
                        program: needs.program.clone(),
                        runtime: chosen.name().to_owned(),
                        command: format!(
                            "ctxloom-next container build --program {}",
                            needs.program
                        ),
                    })),
                    Err(failure) => lacks.push(failure),
                }
                match self.way.proxies.pick(self.way.settings.proxy.as_deref()) {
                    Err(unknown) => lacks.push(boxed(unknown)),
                    Ok(adapter) => match proxy_image(&*runtime, &*self.way.images, &*adapter) {
                        Ok(_) => {}
                        Err(WayFailure::Proxy(e)) => lacks.push(boxed(e)),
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

/// The newest image that ctxloom built for `program`: found by its labels, never by a tag that anybody could give.
fn agent_image(
    runtime: &dyn container_ports::ContainerRuntime,
    program: &str,
) -> Result<Option<ImageFacts>, Failure> {
    let mut images: Vec<ImageFacts> = runtime
        .images_labelled(LABEL_PROGRAM)
        .map_err(boxed)?
        .into_iter()
        .filter(|image| {
            image.labels.get(LABEL_PROGRAM).map(String::as_str) == Some(program)
                && image.labels.get(LABEL_IMAGE).map(String::as_str) == Some("agent")
        })
        .collect();
    images.sort_by(|a, b| a.created.cmp(&b.created));
    Ok(images.pop())
}

#[cfg(test)]
#[path = "ready.test.rs"]
mod tests;
