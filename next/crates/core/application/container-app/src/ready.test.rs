//! ISO-WALL-003: a start in a container finds everything that is missing at once, and makes nothing.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::fakes::{
    FakeAddresses, FakeBeacons, FakeOwners, FakeProject, FakeRuntime, FakeRuntimes,
};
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
        beacons: Arc::new(FakeBeacons::default()),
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

fn an_agent_image(runtime: &FakeRuntime, id: &str, created: &str, program: &str) {
    runtime.state().images.push(ImageFacts {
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
fn everything_there_is_ready_and_the_image_is_the_newest_of_the_program() {
    let rig = rig(FakeRuntimes::podman());
    an_agent_image(&podman(&rig), "sha256:old", "2026-12-01", "claude-code");
    an_agent_image(&podman(&rig), "sha256:new", "2026-12-20", "claude-code");
    an_agent_image(&podman(&rig), "sha256:other", "2026-12-30", "another");
    a_proxy(&rig);
    let ready = rig.containers.ready(&needs(true));
    assert!(ready.is_ready(), "{:?}", codes(&ready));
    assert_eq!(ready.runtime, Some(Runtime::Podman));
    assert_eq!(ready.image.expect("an image").id, "sha256:new");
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
