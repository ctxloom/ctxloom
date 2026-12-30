//! What is asked of the runtimes, by the words of its command line.

use std::path::Path;
use std::time::Duration;

use container_ports::{
    BoxNetwork, BoxRun, BuildContext, Containerfile, ImageBuild, NetworkMake, Runtime,
};

use super::*;

fn a_run(network: BoxNetwork, host_name: bool) -> BoxRun {
    BoxRun {
        name: "ctxloom-next-x".into(),
        image: "sha256:abc".into(),
        network,
        host_name,
        command: vec!["sh".into(), "-c".into(), "true".into()],
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        wait: Duration::from_secs(5),
    }
}

fn has(args: &[String], word: &str) -> bool {
    args.iter().any(|a| a == word)
}

#[test]
fn a_box_has_no_rights_nothing_writable_and_no_environment_of_the_machine_on_both_runtimes() {
    for runtime in Runtime::PREFERENCE {
        let args = run(runtime, &a_run(BoxNetwork::Nothing, false));
        for kept in [
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--read-only",
            "--network=none",
        ] {
            assert!(has(&args, kept), "{runtime:?} lacks {kept}: {args:?}");
        }
        assert!(
            args.iter()
                .all(|a| !a.starts_with("--volume") && a != "-v" && !a.starts_with("--mount")),
            "nothing of the machine goes in: {args:?}"
        );
        let environment: Vec<&String> = args
            .iter()
            .filter(|a| a.starts_with("--env") || *a == "-e" || *a == "-v")
            .collect();
        assert_eq!(
            environment,
            ["--env=HOME=/tmp"],
            "the home is the scratch, and nothing else is given: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a.starts_with("--privileged")),
            "{args:?}"
        );
        assert!(
            has(&args, "--sysctl=net.ipv6.conf.all.disable_ipv6=1"),
            "{args:?}"
        );
    }
}

#[test]
fn the_command_follows_the_image_and_the_image_follows_every_option() {
    let args = run(
        Runtime::Docker,
        &a_run(BoxNetwork::Closed("net1".into()), false),
    );
    let image = args.iter().position(|a| a == "sha256:abc").unwrap();
    assert_eq!(args[image + 1..], ["sh", "-c", "true"]);
    assert!(args[..image].iter().any(|a| a == "--network=net1"));
    assert!(args[..image]
        .windows(2)
        .any(|w| w == ["--label", "io.ctxloom.next.owner=o1"]));
}

#[test]
fn podman_makes_the_agent_an_ordinary_user_and_docker_asks_for_nothing_of_the_kind() {
    assert!(has(
        &run(Runtime::Podman, &a_run(BoxNetwork::Nothing, false)),
        "--userns=keep-id"
    ));
    assert!(!has(
        &run(Runtime::Docker, &a_run(BoxNetwork::Nothing, false)),
        "--userns=keep-id"
    ));
}

#[test]
fn the_default_network_is_the_one_that_is_not_named() {
    let args = run(Runtime::Podman, &a_run(BoxNetwork::Default, false));
    assert!(!args.iter().any(|a| a.starts_with("--network")), "{args:?}");
}

#[test]
fn docker_is_told_the_machines_name_and_podman_has_it_already() {
    let docker = run(Runtime::Docker, &a_run(BoxNetwork::Default, true));
    assert!(
        has(&docker, "--add-host=host.docker.internal:host-gateway"),
        "{docker:?}"
    );
    let podman = run(Runtime::Podman, &a_run(BoxNetwork::Default, true));
    assert!(
        !podman.iter().any(|a| a.starts_with("--add-host")),
        "{podman:?}"
    );
    assert_eq!(host_name(Runtime::Podman), "host.containers.internal");
}

#[test]
fn a_closed_network_is_internal_and_each_runtime_takes_its_own_address_away_its_own_way() {
    let make = NetworkMake {
        name: "n1".into(),
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        walled: true,
    };
    let docker = network_create(Runtime::Docker, &make);
    assert!(has(&docker, "--internal"));
    assert!(
        has(
            &docker,
            "com.docker.network.bridge.gateway_mode_ipv4=isolated"
        ),
        "{docker:?}"
    );
    let podman = network_create(Runtime::Podman, &make);
    assert!(
        has(&podman, "--internal") && has(&podman, "--disable-dns"),
        "{podman:?}"
    );
    for args in [docker, podman] {
        assert_eq!(args.last().unwrap(), "n1");
        assert!(args
            .windows(2)
            .any(|w| w == ["--label", "io.ctxloom.next.owner=o1"]));
    }
}

#[test]
fn a_build_carries_its_arguments_labels_and_target_before_the_file_and_the_context() {
    let build = ImageBuild {
        tag: "ctxloom-next-base:own".into(),
        containerfile: Containerfile::Text(String::new()),
        context: BuildContext::Nothing,
        target: Some("dev".into()),
        args: vec![("BASE_IMAGE".into(), "x:1".into())],
        labels: vec![("io.ctxloom.next.image".into(), "base".into())],
    };
    let args = super::build(
        Runtime::Docker,
        &build,
        Path::new("/s/Containerfile"),
        Path::new("/s"),
    );
    assert_eq!(args[..3], ["build", "--tag", "ctxloom-next-base:own"]);
    assert!(has(&args, "--progress=plain"));
    assert!(args
        .windows(2)
        .any(|w| w == ["--build-arg", "BASE_IMAGE=x:1"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--label", "io.ctxloom.next.image=base"]));
    assert!(args.windows(2).any(|w| w == ["--target", "dev"]));
    assert_eq!(args[args.len() - 3..], ["--file", "/s/Containerfile", "/s"]);
    let podman = super::build(
        Runtime::Podman,
        &build,
        Path::new("/s/Containerfile"),
        Path::new("/s"),
    );
    assert!(!has(&podman, "--progress=plain"));
}

#[test]
fn rootless_is_read_from_what_each_runtime_says_of_itself() {
    assert!(rootless(Runtime::Podman, "true\n"));
    assert!(!rootless(Runtime::Podman, "false\n"));
    assert!(rootless(
        Runtime::Docker,
        "[name=seccomp,profile=builtin name=rootless name=cgroupns]"
    ));
    assert!(!rootless(
        Runtime::Docker,
        "[name=seccomp,profile=builtin name=cgroupns]"
    ));
}

#[test]
fn what_is_found_by_label_is_found_by_the_key_alone_whatever_its_value() {
    assert!(has(
        &containers_labelled("io.ctxloom.next.owner"),
        "label=io.ctxloom.next.owner"
    ));
    assert!(has(
        &networks_labelled("io.ctxloom.next.owner"),
        "label=io.ctxloom.next.owner"
    ));
    assert!(has(
        &images_labelled("io.ctxloom.next.image"),
        "label=io.ctxloom.next.image"
    ));
}

#[test]
fn a_box_that_is_not_there_is_no_failure_to_remove_on_either_runtime() {
    assert_eq!(
        remove_container(Runtime::Podman, "x"),
        ["rm", "--force", "--ignore", "x"]
    );
    assert_eq!(
        remove_container(Runtime::Docker, "x"),
        ["rm", "--force", "x"]
    );
}

#[test]
fn a_network_without_the_wall_is_still_internal_and_keeps_the_runtimes_own_address() {
    let make = NetworkMake {
        name: "n2".into(),
        labels: vec![],
        walled: false,
    };
    for runtime in Runtime::PREFERENCE {
        let args = network_create(runtime, &make);
        assert!(has(&args, "--internal"), "{args:?}");
        assert!(
            !has(&args, "--disable-dns") && !args.iter().any(|a| a.contains("gateway_mode")),
            "{args:?}"
        );
    }
}
