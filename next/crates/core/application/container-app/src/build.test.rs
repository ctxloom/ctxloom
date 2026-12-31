//! ISO-IMAGE-001: what `container build` makes, and what it refuses.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::fakes::{
    leftover_container, FakeAddresses, FakeBeacons, FakeOwners, FakeProject, FakeRuntimes,
};
use container_ports::{
    BoxNetwork, BoxOutcome, BuildContext, Containerfile, DevcontainerFile, Runtime, RuntimeFacts,
    LABEL_IMAGE, LABEL_OWNER, LABEL_PROGRAM,
};

use super::*;
use crate::Containers;

struct Rig {
    runtimes: Arc<FakeRuntimes>,
    owners: Arc<FakeOwners>,
    containers: Containers,
}

fn rig(runtimes: FakeRuntimes, devcontainer: Option<&str>, trusted: bool) -> Rig {
    let runtimes = Arc::new(runtimes);
    let owners = Arc::new(FakeOwners::default());
    let project = FakeProject {
        folder: PathBuf::from("/work/acme"),
        devcontainer: devcontainer.map(|text| DevcontainerFile {
            dir: ".devcontainer".into(),
            text: text.into(),
            path: ".devcontainer/devcontainer.json".into(),
        }),
        trusted,
    };
    let containers = Containers {
        runtimes: runtimes.clone(),
        owners: owners.clone(),
        project: Arc::new(project),
        addresses: Arc::new(FakeAddresses(vec![])),
        beacons: Arc::new(FakeBeacons::default()),
        way: crate::stand_in::way().0,
    };
    Rig {
        runtimes,
        owners,
        containers,
    }
}

fn programs() -> Vec<ImageProgram> {
    vec![
        ImageProgram {
            name: "claude-code".into(),
            layer: "ARG BASE_IMAGE\nFROM ${BASE_IMAGE}\n# claude\n".into(),
            version_command: vec!["claude".into(), "--version".into()],
        },
        ImageProgram {
            name: "opencode".into(),
            layer: "ARG BASE_IMAGE\nFROM ${BASE_IMAGE}\n# opencode\n".into(),
            version_command: vec!["opencode".into(), "--version".into()],
        },
    ]
}

fn request() -> BuildRequest {
    BuildRequest {
        programs: programs(),
        own_base: "FROM scratch\n# ctxloom's own\n".into(),
        own_image: false,
        runtime: None,
        ctxloom_version: "0.0.1-test".into(),
    }
}

fn built(rig: &Rig, request: &BuildRequest) -> (Result<BuildReport, Failure>, Vec<String>) {
    let mut said = Vec::new();
    let report = rig
        .containers
        .build(request, &mut |line| said.push(line.to_owned()), &mut |_| {});
    (report, said)
}

fn podman(rig: &Rig) -> Arc<container_ports::fakes::FakeRuntime> {
    rig.runtimes.fake(Runtime::Podman)
}

fn code_of(result: Result<BuildReport, Failure>) -> String {
    result.expect_err("a refusal").code().to_owned()
}

#[test]
fn without_a_dev_container_ctxloom_brings_the_base_and_each_program_is_laid_on_it() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    let (report, said) = built(&rig, &request());
    let report = report.unwrap();

    assert_eq!(report.runtime, Runtime::Podman);
    assert_eq!(report.base, BaseSource::Own);
    assert_eq!(report.left_out, Vec::<String>::new());
    let builds = podman(&rig).state().builds.clone();
    assert_eq!(builds.len(), 3, "the base, then a layer for each program");
    assert_eq!(
        builds[0].containerfile,
        Containerfile::Text("FROM scratch\n# ctxloom's own\n".into())
    );
    assert_eq!(builds[0].context, BuildContext::Nothing);
    for (layer, program) in builds[1..].iter().zip(["claude-code", "opencode"]) {
        assert_eq!(
            layer.args,
            vec![("BASE_IMAGE".to_owned(), builds[0].tag.clone())]
        );
        assert!(
            layer
                .labels
                .contains(&(LABEL_PROGRAM.to_owned(), program.to_owned())),
            "{layer:?}"
        );
        assert!(layer
            .labels
            .contains(&(LABEL_IMAGE.to_owned(), "agent".to_owned())));
    }
    assert!(builds[0]
        .labels
        .contains(&(LABEL_IMAGE.to_owned(), "base".to_owned())));
    assert!(
        said.iter()
            .any(|l| l == "Building for claude-code from ctxloom's own image ..."),
        "{said:?}"
    );
}

#[test]
fn what_the_runtime_says_while_it_builds_goes_to_the_log_and_not_among_what_the_build_says() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    let (mut said, mut logged) = (Vec::new(), Vec::new());
    rig.containers
        .build(&request(), &mut |l| said.push(l.to_owned()), &mut |l| {
            logged.push(l.to_owned())
        })
        .unwrap();
    assert!(
        logged
            .iter()
            .any(|l| l.starts_with("STEP: build ctxloom-next-base")),
        "{logged:?}"
    );
    assert!(said.iter().all(|l| !l.starts_with("STEP")), "{said:?}");
}

#[test]
fn the_image_that_a_start_uses_is_the_id_of_what_was_built() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    let report = built(&rig, &request()).0.unwrap();
    let state = podman(&rig).state().images.clone();
    for image in &report.images {
        let there = state
            .iter()
            .find(|i| i.tags.contains(&image.tag))
            .expect("the image is there");
        assert_eq!(image.id, there.id);
        assert!(image.id.starts_with("sha256:"));
    }
    assert_eq!(report.images.len(), 2);
    // And it is recorded under the program's name, as the proxy's is: it is what a start takes, and no other.
    for image in &report.images {
        let kept = rig
            .containers
            .way
            .images
            .recorded(Runtime::Podman, &format!("agent-{}", image.program))
            .unwrap();
        assert_eq!(kept.as_deref(), Some(image.id.as_str()));
    }
}

#[test]
fn the_build_tries_the_programs_version_in_a_closed_box_and_says_it() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    let report = built(&rig, &request()).0.unwrap();

    assert_eq!(report.images[0].version, "program 1.2.3");
    let boxes = podman(&rig).state().boxes.clone();
    assert_eq!(boxes.len(), 2);
    let probe = &boxes[0];
    assert_eq!(
        probe.command,
        vec!["claude".to_owned(), "--version".to_owned()]
    );
    assert_eq!(probe.network, BoxNetwork::Nothing);
    assert!(!probe.host_name);
    assert_eq!(probe.image, report.images[0].id);
    assert!(
        probe
            .labels
            .iter()
            .any(|(k, v)| k == LABEL_OWNER && v == "owner-live"),
        "the box carries the owner's label: {probe:?}"
    );
}

#[test]
fn a_trusted_projects_dockerfile_is_the_base_and_what_it_asks_for_beyond_content_is_left_out() {
    let text = r#"{"build": {"dockerfile": "Dockerfile", "context": ".."},
        "mounts": ["a", "b"], "privileged": true, "postCreateCommand": "make"}"#;
    let rig = rig(FakeRuntimes::podman(), Some(text), true);
    let (report, said) = built(&rig, &request());
    let report = report.unwrap();

    assert_eq!(
        report.base,
        BaseSource::Dockerfile {
            path: ".devcontainer/Dockerfile".into()
        }
    );
    assert_eq!(
        report.left_out,
        vec!["2 mounts", "\"privileged\"", "postCreateCommand"]
    );
    let base = podman(&rig).state().builds[0].clone();
    assert_eq!(
        base.containerfile,
        Containerfile::Path("/work/acme/.devcontainer/Dockerfile".into())
    );
    assert_eq!(base.context, BuildContext::Folder("/work/acme".into()));
    assert!(
        said.iter()
            .any(|l| l == "Building for claude-code from .devcontainer/Dockerfile ..."),
        "{said:?}"
    );
}

#[test]
fn a_dev_container_that_names_an_image_has_that_image_for_a_base_without_a_build_of_it() {
    let rig = rig(
        FakeRuntimes::podman(),
        Some(r#"{"image": "acme/dev:3"}"#),
        true,
    );
    let report = built(&rig, &request()).0.unwrap();

    assert_eq!(
        report.base,
        BaseSource::Image {
            name: "acme/dev:3".into()
        }
    );
    let builds = podman(&rig).state().builds.clone();
    assert_eq!(
        builds.len(),
        3,
        "ctxloom's own base, which the check goes by, and a layer for each program; no base of the project's"
    );
    assert_eq!(builds[0].tag, OWN_BASE_TAG);
    assert_eq!(
        builds[1].args,
        vec![("BASE_IMAGE".to_owned(), "acme/dev:3".to_owned())]
    );
}

#[test]
fn a_project_that_is_not_trusted_has_its_dev_container_held_back_and_named() {
    let rig = rig(
        FakeRuntimes::podman(),
        Some(r#"{"build": {"dockerfile": "Dockerfile"}}"#),
        false,
    );
    let report = built(&rig, &request()).0.unwrap();

    assert_eq!(
        report.base,
        BaseSource::OwnHeldBack {
            devcontainer: ".devcontainer/devcontainer.json".into()
        }
    );
    let builds = podman(&rig).state().builds.clone();
    assert!(
        builds
            .iter()
            .all(|b| matches!(b.containerfile, Containerfile::Text(_))),
        "nothing of the project is built: {builds:?}"
    );
}

#[test]
fn ctxloom_s_own_image_is_built_when_the_person_asks_for_it_whatever_the_dev_container_says() {
    let rig = rig(
        FakeRuntimes::podman(),
        Some(r#"{"dockerComposeFile": "x.yml", "service": "a"}"#),
        true,
    );
    let report = built(
        &rig,
        &BuildRequest {
            own_image: true,
            ..request()
        },
    )
    .0
    .unwrap();
    assert_eq!(report.base, BaseSource::Own);
}

#[test]
fn a_dev_container_of_services_is_refused_by_name_and_nothing_is_built() {
    let rig = rig(
        FakeRuntimes::podman(),
        Some(r#"{"dockerComposeFile": "x.yml", "service": "app"}"#),
        true,
    );
    let code = code_of(built(&rig, &request()).0);
    assert_eq!(code, "container-rules-devcontainer-services");
    assert_eq!(podman(&rig).state().calls, Vec::<String>::new());
}

#[test]
fn a_program_that_does_not_run_fails_the_build_and_its_image_is_taken_back() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    podman(&rig).state().on_box = Some(Box::new(|_| {
        Ok(BoxOutcome {
            exit: Some(127),
            stdout: String::new(),
            stderr: "claude: GLIBC_2.38 not found\n".into(),
        })
    }));
    let result = built(&rig, &request()).0;
    let failure = result.expect_err("the program does not run");
    assert_eq!(failure.code(), "container-app-program-does-not-run");
    let args: Vec<String> = failure
        .args()
        .into_iter()
        .map(|(_, v)| format!("{v:?}"))
        .collect();
    assert!(
        args.iter().any(|a| a.contains("GLIBC_2.38 not found")),
        "{args:?}"
    );
    let runtime = podman(&rig);
    let state = runtime.state();
    assert!(
        state
            .removed_images
            .iter()
            .any(|t| t.starts_with("ctxloom-next-claude-code")),
        "{:?}",
        state.removed_images
    );
    assert!(state.images.iter().all(|i| !i
        .tags
        .iter()
        .any(|t| t.starts_with("ctxloom-next-claude-code"))));
}

#[test]
fn what_a_killed_command_left_is_cleared_first_and_counted() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    podman(&rig).state().leftovers = vec![leftover_container("dead"), leftover_container("alive")];
    rig.owners.gone.lock().unwrap().insert("dead".into());
    let (report, _) = built(&rig, &request());
    assert_eq!(report.unwrap().cleared, 1);
    assert_eq!(
        podman(&rig).state().calls[0],
        "remove",
        "before anything is built"
    );
}

#[test]
fn without_a_runtime_that_may_be_used_nothing_is_started_and_the_reason_is_said() {
    let rootful = FakeRuntimes::new(vec![RuntimeFacts {
        runtime: Runtime::Docker,
        answers: true,
        rootless: false,
    }]);
    let rig = rig(rootful, None, true);
    assert_eq!(
        code_of(built(&rig, &request()).0),
        "container-rules-runtime-with-rights"
    );
    assert_eq!(
        rig.runtimes.fake(Runtime::Docker).state().calls,
        Vec::<String>::new()
    );

    let none = self::rig(FakeRuntimes::new(vec![]), None, true);
    assert_eq!(
        code_of(built(&none, &request()).0),
        "container-rules-no-runtime"
    );
}

#[test]
fn a_runtime_that_was_asked_for_and_is_not_installed_is_refused_not_replaced() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    let asked = BuildRequest {
        runtime: Some(Runtime::Docker),
        ..request()
    };
    assert_eq!(
        code_of(built(&rig, &asked).0),
        "container-app-runtime-not-installed"
    );
}

#[test]
fn a_build_that_the_runtime_refuses_says_what_the_runtime_said() {
    let rig = rig(FakeRuntimes::podman(), None, true);
    podman(&rig).state().refuse_build = Some("short-name resolution enforced".into());
    let failure = built(&rig, &request()).0.expect_err("refused");
    assert_eq!(failure.code(), "container-ports-refused");
}

#[test]
fn a_trusted_dev_container_does_not_leave_the_check_without_ctxloom_s_own_base() {
    // The check's boxes are made from `ctxloom-next-base:own` and from nothing else: a build for a project must make it too.
    for text in [
        r#"{"build": {"dockerfile": "Dockerfile", "context": ".."}}"#,
        r#"{"image": "acme/dev:3"}"#,
    ] {
        let rig = rig(FakeRuntimes::podman(), Some(text), true);
        built(&rig, &request()).0.unwrap();
        let builds = podman(&rig).state().builds.clone();
        let own: Vec<_> = builds.iter().filter(|b| b.tag == OWN_BASE_TAG).collect();
        assert_eq!(own.len(), 1, "{text}: {builds:?}");
        assert_eq!(
            own[0].containerfile,
            Containerfile::Text("FROM scratch\n# ctxloom's own\n".into()),
            "ctxloom's own text, none of the project's"
        );
        assert!(own[0].args.is_empty());
    }
}
