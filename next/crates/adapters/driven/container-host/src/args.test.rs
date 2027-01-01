//! What is asked of the runtimes, by the words of its command line.

use std::path::Path;
use std::time::Duration;

use container_ports::{
    BoxNetwork, BoxRun, BuildContext, Containerfile, ImageBuild, NetworkKind, NetworkMake, Runtime,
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

fn a_closed(name: &str) -> container_ports::ClosedNetwork {
    container_ports::ClosedNetwork::of(&container_ports::NetworkFacts {
        name: name.into(),
        kind: Some(NetworkKind::Closed),
        gateway: None,
        subnet: "10.99.0.0/28".into(),
    })
    .unwrap()
}

fn has(args: &[String], word: &str) -> bool {
    args.iter().any(|a| a == word)
}

#[test]
fn a_box_has_no_rights_nothing_writable_and_no_environment_of_the_machine_on_both_runtimes() {
    for runtime in Runtime::PREFERENCE {
        let args = create_box(runtime, &a_run(BoxNetwork::Nothing, false), true);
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
            .filter(|a| {
                (a.starts_with("--env") && *a != "--env-host=false") || *a == "-e" || *a == "-v"
            })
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
    let args = create_box(
        Runtime::Docker,
        &a_run(BoxNetwork::Closed(a_closed("net1")), false),
        true,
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
        &create_box(Runtime::Podman, &a_run(BoxNetwork::Nothing, false), true),
        "--userns=keep-id"
    ));
    assert!(!has(
        &create_box(Runtime::Docker, &a_run(BoxNetwork::Nothing, false), true),
        "--userns=keep-id"
    ));
}

#[test]
fn the_default_network_is_the_one_that_is_not_named() {
    let args = create_box(Runtime::Podman, &a_run(BoxNetwork::Default, false), true);
    assert!(!args.iter().any(|a| a.starts_with("--network")), "{args:?}");
}

#[test]
fn docker_is_told_the_machines_name_and_podman_has_it_already() {
    let docker = create_box(Runtime::Docker, &a_run(BoxNetwork::Default, true), true);
    assert!(
        has(&docker, "--add-host=host.docker.internal:host-gateway"),
        "{docker:?}"
    );
    let podman = create_box(Runtime::Podman, &a_run(BoxNetwork::Default, true), true);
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
        subnet: None,
        kind: NetworkKind::Closed,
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
        subnet: None,
        kind: NetworkKind::ClosedWithHole,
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

fn a_service() -> container_ports::ServiceBox {
    container_ports::ServiceBox {
        name: "ctxloom-next-o1-proxy".into(),
        image: "sha256:feed".into(),
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        networks: vec![
            container_ports::ServiceNetwork {
                name: "closed".into(),
                ip: Some("10.231.7.18".parse().unwrap()),
            },
            container_ports::ServiceNetwork {
                name: "outward".into(),
                ip: None,
            },
        ],
        read_only: vec![("/run/files/1".into(), "/etc/smokescreen".into())],
        command: vec![
            "--config-file".into(),
            "/etc/smokescreen/config.yaml".into(),
        ],
        memory_mb: 256,
        cpus: 1,
        pids: 256,
        host_name: false,
    }
}

#[test]
fn a_service_is_made_with_the_wall_of_every_box_an_empty_environment_and_one_folder_read_only() {
    for runtime in Runtime::PREFERENCE {
        let commands = service_commands(runtime, &a_service(), true);
        let create = &commands[0];
        assert_eq!(&create[..2], ["create", "--name"], "{create:?}");
        for kept in [
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--read-only",
            "--memory=256m",
            "--cpus=1",
            "--pids-limit=256",
            "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
            "--volume=/run/files/1:/etc/smokescreen:ro",
        ] {
            assert!(has(create, kept), "{runtime:?} lacks {kept}: {create:?}");
        }
        assert!(
            !create
                .iter()
                .any(|a| (a.starts_with("--env") && a != "--env-host=false")
                    || a == "-e"
                    || a.starts_with("--privileged")
                    || a.starts_with("--publish")
                    || a == "-p"),
            "{create:?}"
        );
        // The image, then what it is asked to do, last.
        let image = create.iter().position(|a| a == "sha256:feed").unwrap();
        assert_eq!(
            &create[image + 1..],
            ["--config-file", "/etc/smokescreen/config.yaml"]
        );
        assert_eq!(
            commands.last().unwrap(),
            &["start", "ctxloom-next-o1-proxy"]
        );
    }
}

#[test]
fn podman_names_each_network_in_the_one_call_and_docker_joins_the_others_before_the_start() {
    let podman = service_commands(Runtime::Podman, &a_service(), true);
    assert_eq!(podman.len(), 2, "{podman:?}");
    assert!(
        has(&podman[0], "--network=closed:ip=10.231.7.18"),
        "{:?}",
        podman[0]
    );
    assert!(has(&podman[0], "--network=outward"), "{:?}", podman[0]);
    assert!(has(&podman[0], "--userns=keep-id"));

    let docker = service_commands(Runtime::Docker, &a_service(), true);
    assert_eq!(docker.len(), 3, "{docker:?}");
    assert!(has(&docker[0], "--network=closed"), "{:?}", docker[0]);
    assert!(has(&docker[0], "--ip=10.231.7.18"), "{:?}", docker[0]);
    assert!(!has(&docker[0], "--network=outward"));
    assert_eq!(
        docker[1],
        ["network", "connect", "outward", "ctxloom-next-o1-proxy"]
    );
    assert!(!has(&docker[0], "--userns=keep-id"));
}

#[test]
fn a_service_gets_the_runtimes_name_for_the_machine_only_when_it_is_asked_to() {
    let mut service = a_service();
    assert!(!service_commands(Runtime::Docker, &service, true)[0]
        .iter()
        .any(|a| a.starts_with("--add-host")));
    service.host_name = true;
    assert!(has(
        &service_commands(Runtime::Docker, &service, true)[0],
        "--add-host=host.docker.internal:host-gateway"
    ));
}

#[test]
fn a_network_with_a_range_and_one_that_leads_out() {
    let make = NetworkMake {
        name: "n1".into(),
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        subnet: Some("10.231.7.0/28".into()),
        kind: NetworkKind::Closed,
    };
    for runtime in Runtime::PREFERENCE {
        let closed = network_create(runtime, &make);
        assert!(has(&closed, "--internal"), "{closed:?}");
        let at = closed
            .iter()
            .position(|a| a == "--subnet")
            .expect("a range");
        assert_eq!(closed[at + 1], "10.231.7.0/28");
        assert_eq!(closed.last().unwrap(), "n1");

        let out = network_create(
            runtime,
            &NetworkMake {
                kind: NetworkKind::Outward,
                ..make.clone()
            },
        );
        assert!(!has(&out, "--internal"), "{out:?}");
        assert!(!has(&out, "--disable-dns"), "{out:?}");
        assert!(!out.iter().any(|a| a.contains("gateway_mode")), "{out:?}");
        assert!(has(&out, "--subnet"));
    }
}

#[test]
fn what_is_asked_of_a_box_that_stays() {
    assert_eq!(logs("b1"), ["logs", "b1"]);
    assert_eq!(kill("b1"), ["kill", "b1"]);
    assert_eq!(
        running("b1"),
        [
            "container",
            "inspect",
            "--format",
            "{{.State.Running}}",
            "b1"
        ]
    );
    assert_eq!(networks_all(), ["network", "ls", "--quiet"]);
}

#[test]
fn a_container_is_looked_at_by_its_id_field_which_both_runtimes_have_podman_has_no_id_field_for_a_running_one(
) {
    // Found against a running container: podman's `{{.Id}}` is no field there, `{{.ID}}` is one on both runtimes.
    let args = inspect_container("c1");
    let format = args
        .iter()
        .find(|a| a.contains("labels"))
        .expect("a format");
    assert!(format.contains("{{json .ID}}"), "{format}");
    assert!(!format.contains(".Id"), "{format}");
}

#[test]
fn what_a_service_says_is_kept_to_a_size_on_both_runtimes_so_that_an_agent_cannot_fill_the_disk_with_its_log(
) {
    for runtime in Runtime::PREFERENCE {
        let create = &service_commands(runtime, &a_service(), true)[0];
        assert!(
            has(create, "--log-opt=max-size=16m"),
            "{runtime:?}: {create:?}"
        );
        let driver = match runtime {
            Runtime::Podman => "--log-driver=k8s-file",
            Runtime::Docker => "--log-driver=json-file",
        };
        assert!(has(create, driver), "{runtime:?}: {create:?}");
    }
    assert!(has(
        &service_commands(Runtime::Docker, &a_service(), true)[0],
        "--log-opt=max-file=2"
    ));
}

#[test]
fn podman_is_told_not_to_hand_the_persons_proxy_variables_to_a_service() {
    assert!(has(
        &service_commands(Runtime::Podman, &a_service(), true)[0],
        "--http-proxy=false"
    ));
}

#[test]
fn podman_is_told_to_pass_nothing_of_the_persons_environment_into_any_box_whatever_its_own_configuration_says(
) {
    // `--env-host=false` and `--http-proxy=false` override a `containers.conf` that says the opposite; docker passes nothing of its own.
    let run = a_run(BoxNetwork::Nothing, false);
    let podman = [
        create_box(Runtime::Podman, &run, true),
        service_commands(Runtime::Podman, &a_service(), true)[0].clone(),
        agent::create(Runtime::Podman),
    ];
    for args in &podman {
        assert!(
            has(args, "--env-host=false") && has(args, "--http-proxy=false"),
            "{args:?}"
        );
    }
    for args in [
        create_box(Runtime::Docker, &run, true),
        agent::create(Runtime::Docker),
    ] {
        assert!(!has(&args, "--env-host=false"), "{args:?}");
    }
}

mod agent {
    use std::path::PathBuf;

    use container_ports::{AgentBox, Mount, Runtime};

    use super::{a_closed, has};
    use crate::args::{create_agent, start_agent};

    pub(super) fn an_agent() -> AgentBox {
        AgentBox {
            name: "ctxloom-next-o1-agent".into(),
            image: "sha256:abc".into(),
            network: a_closed("ctxloom-next-o1-in"),
            labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
            mounts: vec![
                Mount {
                    outside: PathBuf::from("/trees/swift-otter"),
                    inside: PathBuf::from("/trees/swift-otter"),
                    write: true,
                },
                Mount {
                    outside: PathBuf::from("/opt/ltk"),
                    inside: PathBuf::from("/opt/ltk"),
                    write: false,
                },
            ],
            env: vec![
                ("PLAN_TOKEN".into(), "test-secret-value".into()),
                ("HTTPS_PROXY".into(), "http://10.1.0.2:4750".into()),
            ],
            work_dir: PathBuf::from("/trees/swift-otter"),
            command: vec!["claude".into(), "-p".into()],
            memory_mb: 1024,
        }
    }

    pub(super) fn create(runtime: Runtime) -> Vec<String> {
        create_agent(runtime, &an_agent(), (1000, 1000))
    }

    #[test]
    fn the_agents_box_keeps_none_of_its_output_in_the_runtimes_log_on_either_runtime() {
        for runtime in Runtime::PREFERENCE {
            let create = create_agent(runtime, &an_agent(), (1000, 1000));
            assert!(
                create.iter().any(|a| a == "--log-driver=none"),
                "{runtime:?}: {create:?}"
            );
            assert!(
                !create.iter().any(|a| a.starts_with("--log-opt")),
                "{runtime:?}: no log is kept, so no size is set for one"
            );
        }
    }

    #[test]
    fn an_agents_box_keeps_the_wall_on_both_runtimes_and_has_the_memory_it_is_given_with_no_swap() {
        for runtime in Runtime::PREFERENCE {
            let args = create_agent(runtime, &an_agent(), (1000, 1000));
            for kept in [
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--read-only",
                "--network=ctxloom-next-o1-in",
                "--label=io.ctxloom.next.owner=o1",
            ] {
                assert!(has(&args, kept), "{runtime:?} lacks {kept}: {args:?}");
            }
            // Its memory is the one it is given, swap counted in, so that the limit is a real end; processes are the runtime's.
            assert!(
                has(&args, "--memory=1024m") && has(&args, "--memory-swap=1024m"),
                "{runtime:?}: {args:?}"
            );
            assert!(
                args.iter()
                    .all(|a| !a.contains("pids") && !a.contains("cpus")),
                "{runtime:?}: {args:?}"
            );
            assert_eq!(args.last().map(String::as_str), Some("-p"));
            assert!(has(&args, "sha256:abc"));
        }
    }

    #[test]
    fn mounts_are_read_only_unless_they_say_write_and_the_work_directory_is_the_one_given() {
        let args = create_agent(Runtime::Podman, &an_agent(), (1000, 1000));
        assert!(
            has(&args, "--volume=/trees/swift-otter:/trees/swift-otter:rw"),
            "{args:?}"
        );
        assert!(has(&args, "--volume=/opt/ltk:/opt/ltk:ro"), "{args:?}");
        assert!(has(&args, "--workdir=/trees/swift-otter"), "{args:?}");
    }

    #[test]
    fn a_value_of_the_environment_is_never_in_the_command_line_only_its_name() {
        for runtime in Runtime::PREFERENCE {
            let args = create_agent(runtime, &an_agent(), (1000, 1000));
            assert!(
                !args
                    .iter()
                    .any(|a| a.starts_with("--env=") || a.starts_with("--env-file")),
                "no option of the environment: {args:?}"
            );
            let said = args.join(" ");
            assert!(
                !said.contains("test-secret-value") && !said.contains("4750"),
                "{said}"
            );
        }
    }

    #[test]
    fn the_person_is_the_user_inside_on_each_runtime_by_its_own_way() {
        let podman = create_agent(Runtime::Podman, &an_agent(), (1000, 1001));
        assert!(has(&podman, "--userns=keep-id") && has(&podman, "--http-proxy=false"));
        assert!(
            podman.iter().all(|a| !a.starts_with("--user=")),
            "{podman:?}"
        );
        let docker = create_agent(Runtime::Docker, &an_agent(), (1000, 1001));
        assert!(has(&docker, "--user=1000:1001"), "{docker:?}");
    }

    #[test]
    fn the_box_is_started_attached_with_its_input_open() {
        assert_eq!(
            start_agent("ctxloom-next-o1-agent"),
            [
                "start",
                "--attach",
                "--interactive",
                "ctxloom-next-o1-agent"
            ]
        );
    }

    /// The first process of a box, run with the shell of this machine on a program that shows what it has: the variables are in its
    /// environment, its input goes on from the first byte after the empty line, and a missing or broken beginning ends it at 125.
    mod first_process {
        use std::io::Write as _;
        use std::process::{Command, Stdio};

        use crate::args::{env_file, ENV_FIRST};

        fn run(input: &[u8], program: &[&str]) -> (Option<i32>, String, String) {
            let mut child = Command::new("sh")
                .args(["-c", ENV_FIRST, "sh"])
                .args(program)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("sh");
            child
                .stdin
                .take()
                .expect("input")
                .write_all(input)
                .expect("written");
            let out = child.wait_with_output().expect("its end");
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        }

        #[test]
        fn the_variables_come_into_the_programs_environment_and_the_request_after_them_is_the_programs_input(
        ) {
            let mut input = env_file(&[
                (
                    "PLAN_TOKEN".to_owned(),
                    "test-login=with = and spaces  ".to_owned(),
                ),
                (
                    "LD_PRELOAD".to_owned(),
                    "$(touch /tmp/never) `x` \\n".to_owned(),
                ),
            ])
            .expect("a file");
            input.extend_from_slice(b"the request\n");
            let (code, out, _) = run(&input, &["sh", "-c", "env; read r; echo got:$r"]);
            assert_eq!(code, Some(0), "{out}");
            assert!(
                out.lines()
                    .any(|l| l == "PLAN_TOKEN=test-login=with = and spaces  "),
                "{out}"
            );
            assert!(
                out.lines()
                    .any(|l| l == "LD_PRELOAD=$(touch /tmp/never) `x` \\n"),
                "{out}"
            );
            assert!(out.contains("got:the request"), "{out}");
        }

        #[test]
        fn an_input_that_ends_before_the_empty_line_ends_the_box_and_the_program_never_runs() {
            for input in [&b""[..], b"PLAN_TOKEN=x\n", b"PLAN_TOKEN=x"] {
                let (code, out, said) = run(input, &["echo", "ran"]);
                assert_eq!(code, Some(125), "{input:?}");
                assert!(!out.contains("ran"), "{out}");
                assert!(said.contains("no environment"), "{said}");
            }
        }

        #[test]
        fn a_line_that_is_no_variable_ends_the_box_and_the_program_never_runs() {
            let (code, out, _) = run(b"not a variable\n\n", &["echo", "ran"]);
            assert!(code.is_some_and(|c| c != 0), "{code:?}");
            assert!(!out.contains("ran"), "{out}");
        }

        #[test]
        fn a_name_that_a_shell_could_not_take_is_refused_by_its_name_before_a_box_is_made() {
            for name in ["", "A-B", "A B", "1A", "A=B", "A\nB", "A.B"] {
                let err = env_file(&[(name.to_owned(), "v".to_owned())]).expect_err("refused");
                assert!(
                    format!("{err:?}").contains("VariableNotAllowed"),
                    "{name:?}"
                );
            }
        }
    }
}

mod stream {
    use std::path::PathBuf;
    use std::time::Duration;

    use container_ports::{Runtime, StreamBox};

    use super::has;
    use crate::args::create_stream;

    fn a_stream() -> StreamBox {
        StreamBox {
            name: "ctxloom-next-o1-second".into(),
            image: "sha256:abc".into(),
            labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
            read_only: vec![
                PathBuf::from("/project/.git"),
                PathBuf::from("/boxes/otter/repository"),
            ],
            command: vec!["sh".into(), "-c".into(), "git bundle create -".into()],
            input: b"refs\n".to_vec(),
            max_bytes: 1024,
            within: Duration::from_secs(60),
        }
    }

    /// The second box has no network, no login, no worktree and nothing writable but a small scratch, whatever the runtime.
    #[test]
    fn the_second_box_has_no_network_no_environment_and_sees_only_what_it_is_given_read_only() {
        for runtime in Runtime::PREFERENCE {
            let args = create_stream(runtime, &a_stream(), (1000, 1000), true);
            assert!(has(&args, "--network=none"), "{args:?}");
            assert!(has(&args, "--cap-drop=ALL"), "{args:?}");
            assert!(has(&args, "--security-opt=no-new-privileges"), "{args:?}");
            assert!(has(&args, "--read-only"), "{args:?}");
            assert!(has(&args, "--interactive"), "{args:?}");
            assert!(has(&args, "--log-driver=none"), "{args:?}");
            assert!(has(&args, "--label=io.ctxloom.next.owner=o1"), "{args:?}");
            assert!(
                has(&args, "--volume=/project/.git:/project/.git:ro")
                    && has(
                        &args,
                        "--volume=/boxes/otter/repository:/boxes/otter/repository:ro"
                    ),
                "{args:?}"
            );
            assert_eq!(
                args.iter().filter(|a| a.starts_with("--volume=")).count(),
                2,
                "{args:?}"
            );
            assert!(
                !args.iter().any(|a| a.ends_with(":rw") || a == "--workdir"),
                "{args:?}"
            );
            // A small size for the memory and the processes, and a scratch of a size.
            assert!(args.iter().any(|a| a.starts_with("--memory=")), "{args:?}");
            assert!(
                args.iter().any(|a| a.starts_with("--pids-limit=")),
                "{args:?}"
            );
            assert!(
                args.iter().any(|a| a.starts_with("--tmpfs=/tmp:rw,size=")),
                "{args:?}"
            );
            // The command after the image, as it was given.
            let at = args.iter().position(|a| a == "sha256:abc").unwrap();
            assert_eq!(&args[at + 1..], ["sh", "-c", "git bundle create -"]);
        }
        let podman = create_stream(Runtime::Podman, &a_stream(), (1000, 1000), true);
        assert!(
            has(&podman, "--env-host=false") && has(&podman, "--http-proxy=false"),
            "{podman:?}"
        );
        let docker = create_stream(Runtime::Docker, &a_stream(), (1000, 1001), true);
        assert!(has(&docker, "--user=1000:1001"), "{docker:?}");
    }
}

/// The temporary directories start empty whatever the image has there: podman is told not to copy up, for the four places that its
/// read-only box makes of its own; docker does not copy, and has no switch for it.
#[test]
fn the_temporary_directories_of_an_agents_box_start_empty_and_have_a_size() {
    let podman = agent::create(Runtime::Podman);
    for at in ["/tmp", "/var/tmp", "/run", "/dev/shm"] {
        assert!(
            podman
                .iter()
                .any(|a| a.starts_with(&format!("--tmpfs={at}:rw,size="))
                    && a.ends_with(",notmpcopyup")),
            "{at}: {podman:?}"
        );
    }
    let docker = agent::create(Runtime::Docker);
    assert!(
        docker
            .iter()
            .any(|a| a.starts_with("--tmpfs=/tmp:rw,size=")),
        "{docker:?}"
    );
    assert!(
        docker.iter().all(|a| !a.contains("notmpcopyup")),
        "{docker:?}"
    );
    // The box's own `/tmp` is not bigger than its memory.
    assert!(
        podman
            .iter()
            .any(|a| a == "--tmpfs=/tmp:rw,size=1024m,notmpcopyup"),
        "{podman:?}"
    );
}

/// Every box that names a memory names the swap with it, as the same size: the limit is an end and not a slowing.
#[test]
fn every_box_has_its_swap_counted_in_its_memory() {
    let run = a_run(BoxNetwork::Nothing, false);
    for runtime in Runtime::PREFERENCE {
        for args in [
            create_box(runtime, &run, true),
            service_commands(runtime, &a_service(), true)[0].clone(),
            crate::args::create_stream(runtime, &stream_of(), (1, 1), true),
        ] {
            let memory = args.iter().find(|a| a.starts_with("--memory=")).unwrap();
            let swap = args
                .iter()
                .find(|a| a.starts_with("--memory-swap="))
                .unwrap();
            assert_eq!(
                memory.trim_start_matches("--memory="),
                swap.trim_start_matches("--memory-swap=")
            );
        }
    }
}

fn stream_of() -> container_ports::StreamBox {
    container_ports::StreamBox {
        name: "n".into(),
        image: "i".into(),
        labels: vec![],
        read_only: vec![],
        command: vec![],
        input: vec![],
        max_bytes: 1,
        within: std::time::Duration::from_secs(1),
    }
}

/// The list of system calls is named at the creation (and the build) by the file that holds it, as the first thing after the word.
#[test]
fn the_list_of_system_calls_is_named_right_after_the_word_that_creates() {
    let secured = crate::args::secured(
        vec!["create".into(), "--name".into(), "x".into()],
        std::path::Path::new("/run/s.json"),
    );
    assert_eq!(
        secured[..2],
        ["create", "--security-opt=seccomp=/run/s.json"]
    );
    assert_eq!(secured[2..], ["--name", "x"]);
}

/// A box that is given no memory size (the runtime cannot hold one) is made without the words that name it.
#[test]
fn an_agents_box_that_is_given_no_size_of_memory_names_none() {
    let mut agent = agent::an_agent();
    agent.memory_mb = 0;
    for runtime in Runtime::PREFERENCE {
        let args = crate::args::create_agent(runtime, &agent, (1, 1));
        assert!(
            args.iter().all(|a| !a.starts_with("--memory")),
            "{runtime:?}: {args:?}"
        );
    }
}
