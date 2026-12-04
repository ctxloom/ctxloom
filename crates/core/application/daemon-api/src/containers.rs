//! The `container` verbs, served (owner, 2026-12-03): `check`, `build`,
//! `prune`, `scaffold` and `tooling` run in the daemon, as the daemon: the
//! container runtime and its image storage are the daemon's own (its HOME,
//! its environment), the ones a container child is started under, so what a
//! check or a build says is about the machine a launch will use. The project's
//! configuration is read where the caller stands.
//!
//! A build and a prune stream: the daemon tells each event as the work makes
//! it and the edge pumps them to the caller ([`ContainerStream`]).

use daemon_proto::v1;
use run_ports::Edge;

use crate::server::Api;
use daemon_api_contract::{ApiError, LibraryWriteRequest};

/// Where a container verb runs: the caller's directory, environment and
/// flags, as a process there would read the project.
#[derive(Clone, Debug)]
pub struct ContainerSite {
    pub at: String,
    pub env: Vec<(String, String)>,
    pub flags: library_application::Flags,
}

/// The container use cases, run in the daemon over its runtimes, each in
/// the messages the API answers with. A use case's own refusal or failure is
/// the call's ([`crate::setup_error`]).
pub trait ContainerWork: Send + Sync {
    fn check(
        &self,
        site: &ContainerSite,
        backend: Option<&str>,
    ) -> Result<v1::ContainerCapability, ApiError>;

    /// Build, telling each line the runtime said and then the result.
    fn build(
        &self,
        site: &ContainerSite,
        backend: Option<&str>,
        runtime: Option<&str>,
        tell: &mut dyn FnMut(v1::ImageBuildEvent),
    ) -> Result<(), ApiError>;

    /// Prune (a plan unless `apply`), telling each image's fate.
    fn prune(
        &self,
        site: &ContainerSite,
        runtime: Option<&str>,
        apply: bool,
        min_age: Option<&str>,
        tell: &mut dyn FnMut(v1::ImagePruneEvent),
    ) -> Result<(), ApiError>;

    fn scaffold(&self, site: &ContainerSite) -> Result<v1::ScaffoldDevcontainerResponse, ApiError>;

    fn tooling(&self, site: &ContainerSite) -> Result<v1::ListContainerToolingResponse, ApiError>;
}

/// A container verb's events, as its work tells them: each in order, a
/// failure last, then none. The work runs on a thread of its own and the
/// stream is awaited, so no thread is parked on it.
pub struct ContainerStream<T> {
    events: tokio::sync::mpsc::UnboundedReceiver<Result<T, ApiError>>,
}

impl<T> ContainerStream<T> {
    /// The next event, awaited; none once the work has ended.
    pub async fn next_event(&mut self) -> Option<Result<T, ApiError>> {
        self.events.recv().await
    }

    /// A stream that tells `events` and ends: what an edge's own test serves.
    pub fn told(events: Vec<Result<T, ApiError>>) -> ContainerStream<T> {
        let (tell, heard) = tokio::sync::mpsc::unbounded_channel();
        for event in events {
            let _ = tell.send(event);
        }
        ContainerStream { events: heard }
    }
}

impl<E: Edge + 'static> Api<E> {
    fn container_work(&self) -> Result<&dyn ContainerWork, ApiError> {
        self.containers.as_deref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon runs no container verb".to_string(),
        })
    }

    /// Where `request` is answered.
    async fn container_site<Q: LibraryWriteRequest>(
        &self,
        request: &Q,
    ) -> Result<ContainerSite, ApiError> {
        self.open()?;
        let (site, _) = self
            .resolve(
                request.target(),
                request.caller_cwd(),
                request.caller_env(),
                request.caller_globals(),
            )
            .await?;
        Ok(ContainerSite {
            at: site.at.clone(),
            env: site.env.clone(),
            flags: site.flags.clone(),
        })
    }

    pub(crate) async fn check_container(
        &self,
        request: v1::CheckContainerRequest,
    ) -> Result<v1::ContainerCapability, ApiError> {
        let work = self.container_work()?;
        let site = self.container_site(&request).await?;
        work.check(&site, named(&request.backend))
    }

    pub(crate) async fn scaffold_devcontainer(
        &self,
        request: v1::ScaffoldDevcontainerRequest,
    ) -> Result<v1::ScaffoldDevcontainerResponse, ApiError> {
        let work = self.container_work()?;
        let site = self.container_site(&request).await?;
        work.scaffold(&site)
    }

    pub(crate) async fn list_container_tooling(
        &self,
        request: v1::ListContainerToolingRequest,
    ) -> Result<v1::ListContainerToolingResponse, ApiError> {
        let work = self.container_work()?;
        let site = self.container_site(&request).await?;
        work.tooling(&site)
    }

    /// `BuildContainerImage`: the work runs on a blocking thread, its events
    /// told into the stream as it makes them.
    pub(crate) async fn build_container_image(
        &self,
        request: v1::BuildContainerImageRequest,
    ) -> Result<ContainerStream<v1::ImageBuildEvent>, ApiError> {
        let work = self.container_work_shared()?;
        let site = self.container_site(&request).await?;
        Ok(stream_of(move |tell| {
            work.build(
                &site,
                named(&request.backend),
                named(&request.runtime),
                &mut |event| {
                    let _ = tell.send(Ok(event));
                },
            )
        }))
    }

    /// `PruneContainerImages`, as a build is.
    pub(crate) async fn prune_container_images(
        &self,
        request: v1::PruneContainerImagesRequest,
    ) -> Result<ContainerStream<v1::ImagePruneEvent>, ApiError> {
        let work = self.container_work_shared()?;
        let site = self.container_site(&request).await?;
        Ok(stream_of(move |tell| {
            work.prune(
                &site,
                named(&request.runtime),
                request.apply,
                named(&request.min_age),
                &mut |event| {
                    let _ = tell.send(Ok(event));
                },
            )
        }))
    }

    fn container_work_shared(&self) -> Result<std::sync::Arc<dyn ContainerWork>, ApiError> {
        self.containers.clone().ok_or_else(|| ApiError::Failed {
            detail: "this daemon runs no container verb".to_string(),
        })
    }
}

fn named(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

/// Run `work` on a blocking thread, its sender the stream's: a failure it
/// returns is the stream's last event.
fn stream_of<T: Send + 'static>(
    work: impl FnOnce(&tokio::sync::mpsc::UnboundedSender<Result<T, ApiError>>) -> Result<(), ApiError>
        + Send
        + 'static,
) -> ContainerStream<T> {
    let (tell, heard) = tokio::sync::mpsc::unbounded_channel();
    tokio::task::spawn_blocking(move || {
        if let Err(failed) = work(&tell) {
            let _ = tell.send(Err(failed));
        }
    });
    ContainerStream { events: heard }
}

#[cfg(test)]
#[path = "containers.test.rs"]
mod tests;
