//! The `container` commands wired (S11, owner 2026-12-03): each is a call of
//! the daemon, which runs the use case as itself over its own container
//! runtime and image storage (`ctxloom_compose::containers::for_project`,
//! the construction a container child's launch shares). This process holds
//! no runtime, no use case and no engine: it asks and renders.

use cli_support::Exit;
use ctxloom_cli::{Call, Failure};
use daemon_api_client::ContainerCalls;
use daemon_proto::v1;
use library_application::Flags;
use presentation::Catalog;
use process_env::EnvSnapshot;
use std::sync::Arc;

use crate::library::DaemonServed;

/// The daemon's container verbs for a command of the binary `version`, run
/// in `env`, under the global flags `flags` (they ride each request as its
/// caller's).
pub struct ContainerServed<'a> {
    served: DaemonServed,
    flags: &'a Flags,
}

impl<'a> ContainerServed<'a> {
    pub fn new(env: &Arc<EnvSnapshot>, version: &str, flags: &'a Flags) -> ContainerServed<'a> {
        ContainerServed {
            served: DaemonServed::new(Arc::clone(env), version.to_string()),
            flags,
        }
    }

    fn caller(&self) -> Option<v1::Caller> {
        Some(v1::Caller {
            globals: Some(library_api::reads::globals_of(self.flags)),
            ..v1::Caller::default()
        })
    }

    /// A client of the daemon that mints nothing: `container check` runs
    /// from `init` before the project exists.
    fn client<'w>(
        &self,
        wiring: &'w crate::Wiring,
    ) -> Result<daemon_api_client::Client<crate::daemon::Reach<'w>>, Failure> {
        crate::daemon::preview_client(wiring, &self.served.version)
    }

    fn wiring(&self) -> Result<crate::Wiring, Failure> {
        crate::Wiring::new(Arc::clone(&self.served.env)).map_err(|e| Failure::new(e, Exit::FAILED))
    }
}

impl container_cli::Served for ContainerServed<'_> {
    fn check(
        &self,
        request: v1::CheckContainerRequest,
    ) -> Result<v1::ContainerCapability, Failure> {
        let wiring = self.wiring()?;
        let client = self.client(&wiring)?;
        let request = v1::CheckContainerRequest {
            caller: self.caller(),
            ..request
        };
        crate::daemon::answered(client.check_container("", request))
    }

    fn build(
        &self,
        request: v1::BuildContainerImageRequest,
        on_event: &mut dyn FnMut(v1::ImageBuildEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let wiring = self.wiring()?;
        let client = self.client(&wiring)?;
        let request = v1::BuildContainerImageRequest {
            caller: self.caller(),
            ..request
        };
        let mut stopped = None;
        crate::daemon::answered(async {
            let mut events = client.build_container_image("", request).await?;
            while let Some(next) = events.next().await {
                if let Err(failure) = on_event(next?) {
                    stopped = Some(failure);
                    break;
                }
            }
            Ok(())
        })?;
        stopped.map_or(Ok(()), Err)
    }

    fn prune(
        &self,
        request: v1::PruneContainerImagesRequest,
        on_event: &mut dyn FnMut(v1::ImagePruneEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let wiring = self.wiring()?;
        let client = self.client(&wiring)?;
        let request = v1::PruneContainerImagesRequest {
            caller: self.caller(),
            ..request
        };
        let mut stopped = None;
        crate::daemon::answered(async {
            let mut events = client.prune_container_images("", request).await?;
            while let Some(next) = events.next().await {
                if let Err(failure) = on_event(next?) {
                    stopped = Some(failure);
                    break;
                }
            }
            Ok(())
        })?;
        stopped.map_or(Ok(()), Err)
    }

    fn scaffold(
        &self,
        request: v1::ScaffoldDevcontainerRequest,
    ) -> Result<v1::ScaffoldDevcontainerResponse, Failure> {
        let wiring = self.wiring()?;
        let client = self.client(&wiring)?;
        let request = v1::ScaffoldDevcontainerRequest {
            caller: self.caller(),
            ..request
        };
        crate::daemon::answered(client.scaffold_devcontainer("", request))
    }

    fn tooling(
        &self,
        request: v1::ListContainerToolingRequest,
    ) -> Result<v1::ListContainerToolingResponse, Failure> {
        let wiring = self.wiring()?;
        let client = self.client(&wiring)?;
        let request = v1::ListContainerToolingRequest {
            caller: self.caller(),
            ..request
        };
        crate::daemon::answered(client.list_container_tooling("", request))
    }
}

/// Run `ctxloom container ...`.
pub fn container(
    env: &Arc<EnvSnapshot>,
    version: &str,
    call: &Call<'_>,
    _catalog: &Catalog,
    out: &mut dyn std::io::Write,
) -> Result<Exit, Failure> {
    container_cli::run(
        &ContainerServed::new(env, version, &call.globals),
        call,
        out,
    )
}

/// `container check`'s verdict for `init`: a container runtime is offered
/// only where the daemon's check says one answers.
pub struct ContainerCheck<'a> {
    pub env: &'a Arc<EnvSnapshot>,
    pub version: &'a str,
    pub flags: &'a Flags,
}

impl setup_cli::ContainerReach for ContainerCheck<'_> {
    fn unavailable(&self) -> Option<String> {
        use container_cli::Served as _;
        let served = ContainerServed::new(self.env, self.version, self.flags);
        let report = match served.check(v1::CheckContainerRequest::default()) {
            Ok(report) => report,
            Err(unreadable) => return Some(unreadable.cause.to_string()),
        };
        if report.reachable {
            return None;
        }
        Some(report.guidance.join("; "))
    }
}
