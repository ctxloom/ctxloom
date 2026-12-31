//! ISO-WALL-003: a start in a container finds everything that is missing at once, and makes nothing.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::fakes::{FakeAddresses, FakeOwners, FakeProject, FakeRuntime, FakeRuntimes};
use container_ports::{
    ImageFacts, Runtime, RuntimeFacts, LABEL_IMAGE, LABEL_PROGRAM, LABEL_PROXY_SHA256,
};

use super::*;
use crate::stand_in::PROGRAM_SHA;

struct Rig {
    runtimes: Arc<FakeRuntimes>,
    containers: Containers,
    fakes: crate::stand_in::Fakes,
}

fn rig(runtimes: FakeRuntimes) -> Rig {
    let runtimes = Arc::new(runtimes);
    let (way, fakes) = crate::stand_in::way();
    let containers = Containers {
        runtimes: runtimes.clone(),
        owners: Arc::new(FakeOwners::default()),
        project: Arc::new(FakeProject {
            folder: PathBuf::from("/work/acme"),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![])),
        way,
    };
    Rig {
        runtimes,
        containers,
        fakes,
    }
}

fn needs(token: bool) -> Needs {
    Needs {
        program: "claude-code".to_owned(),
        token: ("PLAN_TOKEN".to_owned(), token),
    }
}

fn podman(rig: &Rig) -> Arc<FakeRuntime> {
    rig.runtimes.fake(Runtime::Podman)
}

fn an_agent_image(rig: &Rig, id: &str, created: &str, program: &str, recorded: bool) {
    podman(rig).state().images.push(ImageFacts {
        id: id.to_owned(),
        size: 1,
        created: created.to_owned(),
        tags: vec![format!("ctxloom-next-{program}:{created}")],
        labels: [
            (LABEL_IMAGE.to_owned(), "agent".to_owned()),
            (LABEL_PROGRAM.to_owned(), program.to_owned()),
        ]
        .into_iter()
        .collect(),
    });
    if recorded {
        rig.fakes
            .images
            .ids
            .lock()
            .unwrap()
            .insert((Runtime::Podman, format!("agent-{program}")), id.to_owned());
    }
}

/// The proxy's program, as `container build --proxy` leaves it: recorded by id, and holding the pinned program.
fn a_proxy(rig: &Rig) {
    podman(rig).state().images.push(ImageFacts {
        id: "sha256:proxy".to_owned(),
        size: 1,
        created: "1".to_owned(),
        tags: vec![],
        labels: [(LABEL_PROXY_SHA256.to_owned(), PROGRAM_SHA.to_owned())]
            .into_iter()
            .collect(),
    });
    rig.fakes.images.ids.lock().unwrap().insert(
        (Runtime::Podman, "stand-in".to_owned()),
        "sha256:proxy".to_owned(),
    );
}

fn codes(ready: &Readiness) -> Vec<String> {
    ready.lacks.iter().map(|l| l.code().to_owned()).collect()
}

#[test]
fn everything_there_is_ready_and_the_image_is_the_one_that_was_recorded_and_no_newer_one_that_only_carries_the_labels(
) {
    let rig = rig(FakeRuntimes::podman());
    an_agent_image(&rig, "sha256:old", "2026-12-01", "claude-code", false);
    an_agent_image(&rig, "sha256:new", "2026-12-20", "claude-code", true);
    an_agent_image(&rig, "sha256:other", "2026-12-30", "claude-code", false);
    a_proxy(&rig);
    let ready = rig.containers.ready(&needs(true));
    assert!(ready.is_ready(), "{:?}", codes(&ready));
    assert_eq!(ready.runtime, Some(Runtime::Podman));
    assert_eq!(ready.image.expect("an image").id, "sha256:new");
}

#[test]
fn an_image_that_only_carries_the_labels_is_missing_and_the_build_command_is_named() {
    let rig = rig(FakeRuntimes::podman());
    an_agent_image(&rig, "sha256:labelled", "2026-12-30", "claude-code", false);
    a_proxy(&rig);
    let ready = rig.containers.ready(&needs(true));
    assert_eq!(codes(&ready), ["container-app-no-agent-image"]);
    assert!(ready.image.is_none());
}

#[test]
fn the_image_the_proxy_and_the_token_missing_are_all_named_at_once() {
    let rig = rig(FakeRuntimes::podman());
    let ready = rig.containers.ready(&needs(false));
    assert_eq!(
        codes(&ready),
        [
            "container-app-no-agent-image",
            "container-ports-proxy-program-missing",
            "container-app-no-token"
        ]
    );
    assert!(ready.image.is_none());
}

#[test]
fn no_runtime_is_named_with_the_token_and_the_rest_is_not_looked_for() {
    let rig = rig(FakeRuntimes::new(vec![RuntimeFacts {
        runtime: Runtime::Podman,
        answers: true,
        rootless: false,
    }]));
    let ready = rig.containers.ready(&needs(false));
    assert_eq!(
        codes(&ready),
        [
            "container-rules-runtime-with-rights",
            "container-app-no-token"
        ]
    );
}

#[test]
fn nothing_is_built_fetched_or_made_to_find_out() {
    let rig = rig(FakeRuntimes::podman());
    let _ = rig.containers.ready(&needs(false));
    let fake = podman(&rig);
    let state = fake.state();
    assert!(
        state.calls.is_empty(),
        "the runtime was asked to act: {:?}",
        state.calls
    );
    assert!(rig.fakes.releases.fetched.lock().unwrap().is_empty());
}

#[test]
fn an_agent_in_a_container_needs_podman_and_docker_alone_is_refused_in_words_that_say_so() {
    let rig = rig(FakeRuntimes::new(vec![RuntimeFacts {
        runtime: Runtime::Docker,
        answers: true,
        rootless: true,
    }]));
    let ready = rig.containers.ready(&needs(true));
    assert_eq!(codes(&ready), ["container-app-agent-needs-podman"]);
    assert!(ready.image.is_none());
    assert!(crate::boxed(crate::AppError::AgentNeedsPodman {
        runtime: "docker".to_owned()
    })
    .to_string()
    .contains("podman"),);
}
