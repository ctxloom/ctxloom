//! The container verbs run in the daemon, where the caller stands, as the
//! daemon: a check is answered by the work the daemon holds, a build streams
//! its output then its result, and a failure ends the stream.

use std::sync::{Arc, Mutex};

use daemon_proto::v1;
use library_application::Library;

use super::{ContainerSite, ContainerStream, ContainerWork};
use crate::library_reads::Libraries;
use crate::server::tests::fixture;
use crate::ApiError;

struct Rooted;

impl Libraries for Rooted {
    fn root(&self, dir: &str, _: &[(String, String)]) -> Option<String> {
        Some(dir.to_string())
    }

    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&Library),
    ) -> Result<(), ApiError> {
        Ok(())
    }

    fn read_deps(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&deps_application::Deps),
    ) -> Result<(), ApiError> {
        Ok(())
    }
}

/// The work, recording where each verb was asked and answering by what it
/// was given.
#[derive(Default)]
struct Told {
    sites: Mutex<Vec<String>>,
    fail_build: bool,
}

impl ContainerWork for Told {
    fn check(
        &self,
        site: &ContainerSite,
        backend: Option<&str>,
    ) -> Result<v1::ContainerCapability, ApiError> {
        self.sites.lock().unwrap().push(site.at.clone());
        Ok(v1::ContainerCapability {
            backend: backend.unwrap_or_default().to_string(),
            runtime: "podman".to_string(),
            ..v1::ContainerCapability::default()
        })
    }

    fn build(
        &self,
        site: &ContainerSite,
        _: Option<&str>,
        runtime: Option<&str>,
        tell: &mut dyn FnMut(v1::ImageBuildEvent),
    ) -> Result<(), ApiError> {
        self.sites.lock().unwrap().push(site.at.clone());
        tell(v1::ImageBuildEvent {
            event: Some(v1::image_build_event::Event::OutputLine(
                "STEP 1".to_string(),
            )),
        });
        if self.fail_build {
            return Err(ApiError::Failed {
                detail: "the build failed".to_string(),
            });
        }
        tell(v1::ImageBuildEvent {
            event: Some(v1::image_build_event::Event::Built(v1::ImageBuilt {
                image: "img".to_string(),
                runtime: runtime.unwrap_or("podman").to_string(),
                outcome: v1::image_built::Outcome::Built as i32,
            })),
        });
        Ok(())
    }

    fn prune(
        &self,
        _: &ContainerSite,
        _: Option<&str>,
        apply: bool,
        _: Option<&str>,
        tell: &mut dyn FnMut(v1::ImagePruneEvent),
    ) -> Result<(), ApiError> {
        tell(v1::ImagePruneEvent {
            event: Some(v1::image_prune_event::Event::Removed(v1::ImageRemoved {
                image: "old".to_string(),
                runtime: "podman".to_string(),
                applied: apply,
            })),
        });
        Ok(())
    }

    fn scaffold(&self, _: &ContainerSite) -> Result<v1::ScaffoldDevcontainerResponse, ApiError> {
        Ok(v1::ScaffoldDevcontainerResponse {
            dir: ".devcontainer".to_string(),
        })
    }

    fn tooling(&self, _: &ContainerSite) -> Result<v1::ListContainerToolingResponse, ApiError> {
        Ok(v1::ListContainerToolingResponse::default())
    }
}

fn caller(cwd: &str) -> Option<v1::Caller> {
    Some(v1::Caller {
        cwd: cwd.to_string(),
        ..v1::Caller::default()
    })
}

async fn drained<T>(mut stream: ContainerStream<T>) -> Vec<Result<T, ApiError>> {
    let mut all = Vec::new();
    while let Some(next) = stream.next_event().await {
        all.push(next);
    }
    all
}

/// The check is the daemon's work, asked at the caller's directory.
#[tokio::test]
async fn a_check_is_answered_by_the_daemons_work_at_the_callers_directory() {
    let told = Arc::new(Told::default());
    let api = fixture(vec![])
        .api
        .reading(Arc::new(Rooted))
        .running_containers(Arc::clone(&told) as Arc<dyn ContainerWork>);
    let report = api
        .check_container(v1::CheckContainerRequest {
            project: "users/me".to_string(),
            backend: "claude-code".to_string(),
            caller: caller("/work/a"),
            ..v1::CheckContainerRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(report.runtime, "podman");
    assert_eq!(report.backend, "claude-code");
    assert_eq!(*told.sites.lock().unwrap(), vec!["/work/a".to_string()]);
}

/// A build tells its output lines in order and then the image it built.
#[tokio::test]
async fn a_build_streams_its_output_then_its_result() {
    let api = fixture(vec![])
        .api
        .reading(Arc::new(Rooted))
        .running_containers(Arc::new(Told::default()));
    let events = drained(
        api.build_container_image(v1::BuildContainerImageRequest {
            project: "users/me".to_string(),
            caller: caller("/work/a"),
            ..v1::BuildContainerImageRequest::default()
        })
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(events.len(), 2);
    assert!(matches!(
        events[0].as_ref().unwrap().event,
        Some(v1::image_build_event::Event::OutputLine(ref line)) if line == "STEP 1"
    ));
    assert!(matches!(
        events[1].as_ref().unwrap().event,
        Some(v1::image_build_event::Event::Built(_))
    ));
}

/// A build that fails ends its stream with the failure, after what it said.
#[tokio::test]
async fn a_failed_build_ends_the_stream_with_the_failure_after_its_output() {
    let api = fixture(vec![])
        .api
        .reading(Arc::new(Rooted))
        .running_containers(Arc::new(Told {
            fail_build: true,
            ..Told::default()
        }));
    let events = drained(
        api.build_container_image(v1::BuildContainerImageRequest {
            project: "users/me".to_string(),
            caller: caller("/work/a"),
            ..v1::BuildContainerImageRequest::default()
        })
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(events.len(), 2);
    assert!(events[0].is_ok());
    assert!(matches!(events[1], Err(ApiError::Failed { .. })));
}

/// A prune is a plan unless it is told to apply.
#[tokio::test]
async fn a_prune_without_apply_says_what_would_be_removed() {
    let api = fixture(vec![])
        .api
        .reading(Arc::new(Rooted))
        .running_containers(Arc::new(Told::default()));
    let events = drained(
        api.prune_container_images(v1::PruneContainerImagesRequest {
            project: "users/me".to_string(),
            caller: caller("/work/a"),
            ..v1::PruneContainerImagesRequest::default()
        })
        .await
        .unwrap(),
    )
    .await;
    let Some(v1::image_prune_event::Event::Removed(removed)) =
        events[0].as_ref().unwrap().event.clone()
    else {
        panic!("a removal")
    };
    assert!(!removed.applied);
}

/// A daemon wired with no container work refuses, never answers for nothing.
#[tokio::test]
async fn a_daemon_with_no_container_work_fails_the_call() {
    let api = fixture(vec![]).api.reading(Arc::new(Rooted));
    let failed = api
        .check_container(v1::CheckContainerRequest {
            project: "users/me".to_string(),
            caller: caller("/work/a"),
            ..v1::CheckContainerRequest::default()
        })
        .await;
    assert!(matches!(failed, Err(ApiError::Failed { .. })));
}
