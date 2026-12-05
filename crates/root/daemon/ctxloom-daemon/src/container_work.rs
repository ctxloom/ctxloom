//! The `container` verbs, run in the daemon (owner, 2026-12-03). The use
//! cases read the project where the caller stands, as a process there would
//! (the caller's directory, environment and flags), and drive the container
//! engine under the DAEMON's own environment: the engine and image storage a
//! container child is started under, so a check, a build and a launch speak
//! of one machine and never of the caller's relocated HOME.

use std::path::PathBuf;
use std::sync::Arc;

use cli_support::ExitClass;
use container_application::{CheckReport, ContainerError, PruneOutcome, PruneStep};
use daemon_api::{ApiError, ContainerSite, ContainerWork};
use daemon_proto::v1;
use process_env::EnvSnapshot;

/// What runs the verbs: ctxloom's `home` and `temp`, and the daemon's `env`.
pub(crate) struct ContainerWorkers {
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
    pub(crate) env: Arc<EnvSnapshot>,
}

/// The `container` verbs' work, run here as the daemon: an image a build
/// makes is the one a container child's launch starts from.
pub(crate) fn workers(
    home: &std::path::Path,
    temp: &std::path::Path,
    env: &Arc<EnvSnapshot>,
) -> Arc<ContainerWorkers> {
    Arc::new(ContainerWorkers {
        home: home.to_path_buf(),
        temp: temp.to_path_buf(),
        env: Arc::clone(env),
    })
}

impl ContainerWorkers {
    /// The use cases for `site`'s project, the engine under the daemon's env.
    fn at(
        &self,
        site: &ContainerSite,
        with_devcontainer: bool,
    ) -> Result<ctxloom_compose::containers::ProjectContainers, ApiError> {
        let at = if site.at.is_empty() {
            self.home.display().to_string()
        } else {
            site.at.clone()
        };
        let pairs = site
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        let wiring = super::caller_wiring(&self.home, &self.temp, (&at, None), pairs);
        ctxloom_compose::containers::for_project(&wiring, &self.env, &site.flags, with_devcontainer)
            .map_err(|e| ApiError::diagnosed(&e))
    }
}

/// A use case's refusal or failure, as the call's.
fn failed(error: &ContainerError) -> ApiError {
    daemon_api::setup_error(error, error.exit())
}

fn capability(report: CheckReport) -> v1::ContainerCapability {
    v1::ContainerCapability {
        backend: report.backend,
        in_container: report.in_container,
        markers: report.markers,
        runtime: report.runtime,
        reachable: report.reachable,
        image: report.image,
        image_present: report.image_present,
        shared_fs: report.shared_fs,
        guidance: report.guidance,
    }
}

/// One image's fate as the call's event: told the moment the use case knows
/// it, `applied` false for a plan.
fn prune_event(step: &PruneStep) -> v1::ImagePruneEvent {
    let image = step.image.clone();
    let runtime = step.runtime.clone();
    let event = match step.outcome {
        PruneOutcome::Kept => v1::image_prune_event::Event::Kept(v1::ImageKept {
            image,
            runtime,
            reason: v1::image_kept::Reason::RemovalFailed as i32,
        }),
        PruneOutcome::Removed | PruneOutcome::WouldRemove => {
            v1::image_prune_event::Event::Removed(v1::ImageRemoved {
                image,
                runtime,
                applied: step.outcome == PruneOutcome::Removed,
            })
        }
    };
    v1::ImagePruneEvent { event: Some(event) }
}

impl ContainerWork for ContainerWorkers {
    fn check(
        &self,
        site: &ContainerSite,
        backend: Option<&str>,
    ) -> Result<v1::ContainerCapability, ApiError> {
        // A project with no devcontainer to read is no refusal of a check.
        let containers = self.at(site, true)?;
        containers
            .check(backend)
            .map(capability)
            .map_err(|e| failed(&e))
    }

    fn build(
        &self,
        site: &ContainerSite,
        backend: Option<&str>,
        runtime: Option<&str>,
        tell: &mut dyn FnMut(v1::ImageBuildEvent),
    ) -> Result<(), ApiError> {
        let containers = self.at(site, true)?;
        let report = containers
            .build(backend, runtime, &mut |line| {
                tell(v1::ImageBuildEvent {
                    event: Some(v1::image_build_event::Event::OutputLine(line.to_string())),
                });
            })
            .map_err(|e| failed(&e))?;
        let outcome = if report.built {
            v1::image_built::Outcome::Built
        } else {
            v1::image_built::Outcome::AlreadyPresent
        };
        tell(v1::ImageBuildEvent {
            event: Some(v1::image_build_event::Event::Built(v1::ImageBuilt {
                image: report.image,
                runtime: report.runtime,
                outcome: outcome as i32,
            })),
        });
        Ok(())
    }

    fn prune(
        &self,
        site: &ContainerSite,
        runtime: Option<&str>,
        apply: bool,
        min_age: Option<&str>,
        tell: &mut dyn FnMut(v1::ImagePruneEvent),
    ) -> Result<(), ApiError> {
        let containers = self.at(site, true)?;
        containers
            .prune(runtime, apply, min_age, &mut |step| tell(prune_event(step)))
            .map_err(|e| failed(&e))?;
        Ok(())
    }

    fn scaffold(&self, site: &ContainerSite) -> Result<v1::ScaffoldDevcontainerResponse, ApiError> {
        let containers = self.at(site, false)?;
        containers
            .scaffold()
            .map(|report| v1::ScaffoldDevcontainerResponse { dir: report.dir })
            .map_err(|e| failed(&e))
    }

    fn tooling(&self, site: &ContainerSite) -> Result<v1::ListContainerToolingResponse, ApiError> {
        let containers = self.at(site, false)?;
        containers
            .tooling()
            .map(|report| v1::ListContainerToolingResponse {
                instructions: report.instructions,
                declarations: report
                    .declarations
                    .into_iter()
                    .map(|d| v1::ContainerToolingDeclaration {
                        source: d.source,
                        content: d.content,
                    })
                    .collect(),
            })
            .map_err(|e| failed(&e))
    }
}

#[cfg(test)]
#[path = "container_work.test.rs"]
mod tests;
