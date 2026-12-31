//! The runtimes by their command lines, against stand-ins that log what they were asked and answer as a runtime would: no real
//! runtime is run, and no image is built.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use container_ports::{
    BoxNetwork, BoxRun, BuildContext, Containerfile, ImageBuild, Kind, NetworkMake, Runtime,
    RuntimeError, Runtimes,
};
use file_system::{Fs, Perms, Rooted};
use os::Mode;
use process_env::EnvSnapshot;

use super::HostRuntimes;

struct Lab {
    fs: Arc<Rooted>,
    /// The host's path of the stand-ins' world, where they write what a test reads.
    root: PathBuf,
    bin: PathBuf,
    log: PathBuf,
    env: Vec<(String, String)>,
}

impl Lab {
    fn new() -> Lab {
        let fs = Arc::new(Rooted::temp().unwrap());
        let bin = os::fixture("/bin");
        fs.create_dir_all(&bin, Mode::DIR).unwrap();
        let log = os::fixture("/runtime.log");
        fs.write_atomic(&log, b"", Perms::Exact(Mode::from_bits(0o644)))
            .unwrap();
        let root = fs.real_path(&os::fixture("/")).unwrap();
        Lab {
            fs,
            root,
            bin,
            log,
            env: vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("HOME".into(), "/home/alice".into()),
            ],
        }
    }

    /// A runtime `name` that logs its command line and then runs `body`.
    fn runtime(&self, name: &str, body: &str) {
        let log = self.fs.real_path(&self.log).unwrap();
        let text = format!("#!/bin/sh\necho \"$*\" >> '{}'\n{body}\n", log.display());
        fixture_program::install_program(&*self.fs, &self.bin.join(name), &text).unwrap();
    }

    fn runtimes(&self) -> HostRuntimes {
        HostRuntimes::new(
            self.fs.clone(),
            Arc::new(EnvSnapshot::of(self.env.clone())),
            vec![self.bin.clone()],
            os::fixture("/scratch"),
        )
    }

    fn logged(&self) -> Vec<String> {
        String::from_utf8(self.fs.read(&self.log).unwrap())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

const IMAGE_JSON: &str = r#"[{"Id":"sha256:aa11","RepoTags":["t:1"],"Created":"2026-12-29T00:00:00Z","Size":7,"Config":{"Labels":{"io.ctxloom.next.image":"base"}}}]"#;

#[test]
fn a_runtime_that_is_installed_is_asked_whether_it_answers_and_whether_it_has_rights() {
    let lab = Lab::new();
    lab.runtime("podman", "echo true");
    lab.runtime(
        "docker",
        "echo '[name=seccomp,profile=builtin name=cgroupns]'",
    );
    let found = lab.runtimes().installed();
    let said: Vec<(Runtime, bool, bool)> = found
        .iter()
        .map(|f| (f.runtime, f.answers, f.rootless))
        .collect();
    assert_eq!(
        said,
        vec![
            (Runtime::Podman, true, true),
            (Runtime::Docker, true, false)
        ]
    );
    assert_eq!(
        lab.logged(),
        vec![
            "info --format {{.Host.Security.Rootless}}",
            "info --format {{.SecurityOptions}}"
        ]
    );
}

#[test]
fn a_runtime_that_is_not_there_is_not_listed_and_one_that_fails_does_not_answer() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        "echo 'Cannot connect to the Docker daemon' >&2; exit 1",
    );
    let found = lab.runtimes().installed();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].runtime, found[0].answers, found[0].rootless),
        (Runtime::Docker, false, false)
    );
}

#[test]
fn a_runtime_is_given_what_it_needs_to_find_itself_and_nothing_of_the_callers_login() {
    let mut lab = Lab::new();
    lab.env
        .push(("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-secret".into()));
    lab.env.push((
        "CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN".into(),
        "sk-other".into(),
    ));
    lab.env
        .push(("XDG_RUNTIME_DIR".into(), "/run/user/1000".into()));
    lab.runtime(
        "podman",
        &format!("env | sort > '{}/seen.env'; echo true", lab.root.display()),
    );
    let _ = lab.runtimes().installed();
    let said = String::from_utf8(lab.fs.read(&os::fixture("/seen.env")).unwrap()).unwrap();
    assert!(said.contains("HOME=/home/alice"), "{said}");
    assert!(said.contains("XDG_RUNTIME_DIR=/run/user/1000"), "{said}");
    assert!(
        !said.contains("sk-secret") && !said.contains("sk-other"),
        "{said}"
    );
    assert!(!said.contains("OAUTH"), "{said}");
}

#[test]
fn an_image_is_built_from_text_in_a_folder_that_is_made_for_it_and_taken_away_again() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        &format!(
            "case \"$1\" in\n build) f=\"\"; for a in \"$@\"; do if [ \"$p\" = --file ]; then f=\"$a\"; fi; p=\"$a\"; done; cat \"$f\" > '{}/built.txt'; echo 'STEP 1'; echo 'done' >&2;;\n image) echo '{IMAGE_JSON}';;\nesac",
            lab.root.display()
        ),
    );
    let runtime = lab.runtimes().open(Runtime::Podman);
    let mut said = Vec::new();
    let image = runtime
        .build(
            &ImageBuild {
                tag: "t:1".into(),
                containerfile: Containerfile::Text("FROM scratch\n".into()),
                context: BuildContext::Nothing,
                target: None,
                args: vec![],
                labels: vec![("io.ctxloom.next.image".into(), "base".into())],
            },
            &mut |line| said.push(line.to_owned()),
        )
        .unwrap();
    assert_eq!(image.id, "sha256:aa11");
    assert_eq!(image.labels["io.ctxloom.next.image"], "base");
    assert_eq!(said, vec!["STEP 1", "done"]);
    let written = String::from_utf8(lab.fs.read(&os::fixture("/built.txt")).unwrap()).unwrap();
    assert_eq!(
        written, "FROM scratch\n",
        "the build was given the text as a file"
    );
    let left = lab
        .fs
        .read_dir(&os::fixture("/scratch"))
        .unwrap_or_default();
    assert!(left.is_empty(), "the folder of the build is gone: {left:?}");
}

#[test]
fn a_build_that_the_runtime_refuses_says_its_last_words_and_leaves_nothing_behind() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        "echo 'step 1' >&2; echo 'ERROR: failed to solve: debian: not found' >&2; exit 1",
    );
    let runtime = lab.runtimes().open(Runtime::Docker);
    let refused = runtime
        .build(
            &ImageBuild {
                tag: "t:1".into(),
                containerfile: Containerfile::Text("FROM nothing\n".into()),
                context: BuildContext::Nothing,
                target: None,
                args: vec![],
                labels: vec![],
            },
            &mut |_| {},
        )
        .unwrap_err();
    match refused {
        RuntimeError::Refused { runtime, last, .. } => {
            assert_eq!(runtime, "docker");
            assert!(
                last.contains("failed to solve: debian: not found"),
                "{last}"
            );
        }
        other => panic!("{other:?}"),
    }
    let left = lab
        .fs
        .read_dir(&os::fixture("/scratch"))
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

fn a_box(wait: Duration) -> BoxRun {
    BoxRun {
        name: "ctxloom-next-b1".into(),
        image: "sha256:aa11".into(),
        network: BoxNetwork::Nothing,
        host_name: false,
        command: vec!["claude".into(), "--version".into()],
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        wait,
    }
}

#[test]
fn a_box_says_what_it_said_and_is_removed_after_it() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        "case \"$1\" in inspect) echo '[\"PATH=/bin\",\"HOME=/tmp\"]';; start) echo '2.1.334 (Claude Code)'; echo oops >&2; exit 3;; esac",
    );
    let outcome = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_box(&a_box(Duration::from_secs(30)))
        .unwrap();
    assert_eq!(outcome.exit, Some(3));
    assert_eq!(outcome.stdout.trim(), "2.1.334 (Claude Code)");
    assert_eq!(outcome.stderr.trim(), "oops");
    let log = lab.logged();
    assert!(
        log[0].starts_with("create --name ctxloom-next-b1 "),
        "{log:?}"
    );
    assert_eq!(
        log[1],
        "inspect --format {{json .Config.Env}} ctxloom-next-b1"
    );
    assert_eq!(log[2], "start --attach ctxloom-next-b1");
    assert_eq!(log[3], "rm --force --ignore ctxloom-next-b1");
}

#[test]
fn a_box_that_the_runtime_made_with_a_proxy_variable_in_it_is_removed_and_never_started() {
    // Docker's own configuration (`proxies` in its config.json) puts variables into every box that it makes: it is looked at before the
    // box can do anything, for an agent's box as for the proxy's.
    let lab = Lab::new();
    lab.runtime(
        "docker",
        r#"case "$1" in
 inspect) echo '["PATH=/bin","HOME=/tmp","HTTP_PROXY=http://elsewhere:3128"]';;
esac"#,
    );
    let failed = lab
        .runtimes()
        .open(Runtime::Docker)
        .run_box(&a_box(Duration::from_secs(30)))
        .unwrap_err();
    assert!(
        matches!(&failed, RuntimeError::Unexpected { what, .. } if what.contains("HTTP_PROXY")),
        "{failed:?}"
    );
    let log = lab.logged();
    assert!(
        !log.iter()
            .any(|l| l.starts_with("start ") || l.starts_with("run ")),
        "the box was started: {log:?}"
    );
    assert!(
        log.iter().any(|l| l.starts_with("rm --force")),
        "and it is removed: {log:?}"
    );
}

#[test]
fn a_box_that_outlasts_its_time_is_ended_and_removed_all_the_same() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        "case \"$1\" in inspect) echo '[\"PATH=/bin\"]';; start) exec sleep 600;; esac",
    );
    let runtime = lab.runtimes().open(Runtime::Docker);
    let ended = runtime
        .run_box(&a_box(Duration::from_millis(300)))
        .unwrap_err();
    assert!(matches!(ended, RuntimeError::TimedOut { .. }), "{ended:?}");
    assert_eq!(lab.logged().last().unwrap(), "rm --force ctxloom-next-b1");
}

#[test]
fn what_carries_the_label_is_found_by_it_and_what_does_not_is_not_taken() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        r#"case "$1 $2" in
 "ps --all") echo c1; echo c2;;
 "network ls") echo n1;;
 "inspect --format") case "$4" in
   c1) echo '{"id":"c1","name":"/box-1","labels":{"io.ctxloom.next.owner":"o1"}}';;
   c2) echo '{"id":"c2","name":"/mine","labels":{"another":"x"}}';;
  esac;;
 "network inspect") echo '{"id":"n1","name":"net-1","labels":{"io.ctxloom.next.owner":"o2"}}';;
esac"#,
    );
    let found = lab
        .runtimes()
        .open(Runtime::Podman)
        .labelled("io.ctxloom.next.owner")
        .unwrap();
    let said: Vec<(Kind, &str, &str)> = found
        .iter()
        .map(|t| (t.kind, t.id.as_str(), t.owner.as_str()))
        .collect();
    assert_eq!(
        said,
        vec![(Kind::Container, "c1", "o1"), (Kind::Network, "n1", "o2")]
    );
}

#[test]
fn a_container_and_a_network_are_removed_each_its_own_way() {
    let lab = Lab::new();
    lab.runtime("docker", "true");
    let runtime = lab.runtimes().open(Runtime::Docker);
    let thing = |kind, id: &str| container_ports::Labelled {
        kind,
        id: id.into(),
        name: String::new(),
        owner: "o1".into(),
    };
    runtime.remove(&thing(Kind::Container, "c1")).unwrap();
    runtime.remove(&thing(Kind::Network, "n1")).unwrap();
    assert_eq!(lab.logged(), vec!["rm --force c1", "network rm n1"]);
}

#[test]
fn a_closed_network_is_made_and_its_gateway_read_from_the_runtime() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        r#"case "$1 $2" in
 "network inspect") echo '[{"Internal":true,"Options":{"com.docker.network.bridge.gateway_mode_ipv4":"isolated"},"IPAM":{"Config":[{"Subnet":"172.30.0.0/24"}]}}]';;
esac"#,
    );
    let facts = lab
        .runtimes()
        .open(Runtime::Docker)
        .make_network(&NetworkMake {
            name: "n1".into(),
            labels: vec![],
            subnet: None,
            kind: container_ports::NetworkKind::Closed,
        })
        .unwrap();
    assert_eq!(facts.gateway, Some("172.30.0.1".parse().unwrap()));
    let log = lab.logged();
    assert!(log[0].starts_with("network create --internal"), "{log:?}");
    assert_eq!(log[1], "network inspect n1");
}

#[test]
fn an_image_that_is_not_there_is_none_and_not_an_error() {
    let lab = Lab::new();
    lab.runtime("podman", "echo 'Error: no such image' >&2; exit 1");
    assert_eq!(
        lab.runtimes()
            .open(Runtime::Podman)
            .image("nothing:1")
            .unwrap(),
        None
    );
}

#[test]
fn the_images_that_carry_a_label_are_listed_by_it() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        &format!("case \"$1\" in images) echo aa11; echo aa11;; image) echo '{IMAGE_JSON}';; esac"),
    );
    let found = lab
        .runtimes()
        .open(Runtime::Docker)
        .images_labelled("io.ctxloom.next.image")
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].tags, vec!["t:1"]);
    let log = lab.logged();
    assert_eq!(
        log[1], "image inspect aa11",
        "the same id is asked about once: {log:?}"
    );
}

#[test]
fn a_network_that_is_not_as_it_was_asked_is_removed_and_refused() {
    let lab = Lab::new();
    // The runtime passed over the option without a word.
    lab.runtime(
        "docker",
        r#"case "$1 $2" in
 "network inspect") echo '[{"Internal":true,"Options":{},"IPAM":{"Config":[{"Subnet":"172.30.0.0/24","Gateway":"172.30.0.1"}]}}]';;
esac"#,
    );
    let failed = lab
        .runtimes()
        .open(Runtime::Docker)
        .make_network(&NetworkMake {
            name: "n1".into(),
            labels: vec![],
            subnet: None,
            kind: container_ports::NetworkKind::Closed,
        })
        .unwrap_err();
    assert!(
        matches!(&failed, RuntimeError::Unexpected { what, .. } if what.contains("gateway mode")),
        "{failed:?}"
    );
    assert!(
        lab.logged().iter().any(|l| l == "network rm n1"),
        "{:?}",
        lab.logged()
    );
}

fn a_service_box() -> container_ports::ServiceBox {
    container_ports::ServiceBox {
        name: "b1".into(),
        image: "sha256:feed".into(),
        labels: vec![],
        networks: vec![container_ports::ServiceNetwork {
            name: "n1".into(),
            ip: None,
        }],
        read_only: vec![],
        command: vec![],
        memory_mb: 256,
        cpus: 1,
        pids: 256,
        host_name: false,
    }
}

#[test]
fn a_box_made_with_a_proxy_variable_in_it_is_removed_before_it_is_started() {
    let lab = Lab::new();
    lab.runtime(
        "docker",
        r#"case "$1" in
 inspect) echo '["PATH=/bin","HTTP_PROXY=http://elsewhere:3128"]';;
esac"#,
    );
    let failed = lab
        .runtimes()
        .open(Runtime::Docker)
        .start_service(&a_service_box())
        .unwrap_err();
    assert!(
        matches!(&failed, RuntimeError::Unexpected { what, .. } if what.contains("HTTP_PROXY")),
        "{failed:?}"
    );
    let log = lab.logged();
    assert!(!log.iter().any(|l| l.starts_with("start ")), "{log:?}");
    assert!(log.iter().any(|l| l == "rm --force b1"), "{log:?}");
}

#[test]
fn a_box_with_the_environment_of_an_image_that_says_nothing_is_started() {
    let lab = Lab::new();
    lab.runtime("docker", r#"case "$1" in inspect) echo 'null';; esac"#);
    lab.runtimes()
        .open(Runtime::Docker)
        .start_service(&a_service_box())
        .unwrap();
    assert!(
        lab.logged().iter().any(|l| l == "start b1"),
        "{:?}",
        lab.logged()
    );
}

mod agent {
    use std::io::{Read, Write};
    use std::path::PathBuf;

    use container_ports::{AgentBox, ClosedNetwork, Mount, NetworkFacts, NetworkKind};

    use super::*;

    fn an_agent() -> AgentBox {
        AgentBox {
            name: "ctxloom-next-o1-agent".into(),
            image: "sha256:aa11".into(),
            network: ClosedNetwork::of(&NetworkFacts {
                name: "ctxloom-next-o1-in".into(),
                kind: Some(NetworkKind::Closed),
                gateway: None,
                subnet: String::new(),
            })
            .unwrap(),
            labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
            mounts: vec![Mount {
                outside: PathBuf::from("/trees/a"),
                inside: PathBuf::from("/trees/a"),
                write: true,
            }],
            env: vec![("PLAN_TOKEN".into(), "test-secret-value".into())],
            image_env: vec!["COLORTERM".into()],
            work_dir: PathBuf::from("/trees/a"),
            command: vec!["claude".into()],
        }
    }

    /// A runtime whose `inspect` says `env`, whose `start` echoes its input, says a line on each output and ends with 4.
    fn lab(env: &str) -> Lab {
        let lab = Lab::new();
        let seen = lab.root.join("seen.env");
        lab.runtime(
            "podman",
            &format!(
                "case \"$1\" in create) echo \"token=${{PLAN_TOKEN:-none}}\" >> '{}';; inspect) echo '{env}';; start) cat; echo said; echo oops >&2; exit 4;; esac",
                seen.display()
            ),
        );
        lab
    }

    #[test]
    fn an_agents_box_has_its_input_and_two_outputs_as_streams_and_is_removed_by_the_wait() {
        let lab = lab(r#"["PATH=/bin","HOME=/h","PLAN_TOKEN=x","COLORTERM=truecolor"]"#);
        let (running, mut pipes) = lab
            .runtimes()
            .open(Runtime::Podman)
            .start_agent(&an_agent())
            .unwrap();
        assert_eq!(running.name(), "ctxloom-next-o1-agent");
        pipes.stdin.write_all(b"the request\n").unwrap();
        drop(pipes.stdin);
        let (mut said, mut complained) = (String::new(), String::new());
        pipes.stdout.read_to_string(&mut said).unwrap();
        pipes.stderr.read_to_string(&mut complained).unwrap();
        assert_eq!(
            (said.as_str(), complained.as_str()),
            ("the request\nsaid\n", "oops\n")
        );
        assert_eq!(running.wait().unwrap(), Some(4));
        let log = lab.logged();
        assert!(log.last().unwrap().starts_with("rm --force"), "{log:?}");
        assert!(
            log.iter()
                .any(|l| l == "start --attach --interactive ctxloom-next-o1-agent"),
            "{log:?}"
        );
    }

    #[test]
    fn the_value_of_a_variable_reaches_the_runtime_in_its_environment_and_no_log_or_command_line_holds_it(
    ) {
        let lab = lab(r#"["PATH=/bin","PLAN_TOKEN=x"]"#);
        let (running, pipes) = lab
            .runtimes()
            .open(Runtime::Podman)
            .start_agent(&an_agent())
            .unwrap();
        drop(pipes);
        let _ = running.wait();
        let seen = String::from_utf8(lab.fs.read(&os::fixture("/seen.env")).unwrap()).unwrap();
        assert_eq!(seen.trim(), "token=test-secret-value");
        assert!(
            !lab.logged().join("\n").contains("test-secret-value"),
            "a command line held it"
        );
    }

    #[test]
    fn a_box_with_a_variable_that_nobody_allowed_is_removed_and_never_started() {
        let lab = lab(r#"["PATH=/bin","PLAN_TOKEN=x","HTTP_PROXY=http://elsewhere:3128"]"#);
        let failed = lab
            .runtimes()
            .open(Runtime::Podman)
            .start_agent(&an_agent())
            .err()
            .expect("refused");
        assert!(
            matches!(&failed, RuntimeError::Unexpected { what, .. } if what.contains("HTTP_PROXY") && !what.contains("PLAN_TOKEN")),
            "{failed:?}"
        );
        let log = lab.logged();
        assert!(!log.iter().any(|l| l.starts_with("start ")), "{log:?}");
        assert!(log.iter().any(|l| l.starts_with("rm --force")), "{log:?}");
    }

    #[test]
    fn a_directory_whose_name_a_runtime_could_misread_is_refused_by_name_before_anything_is_made() {
        for bad in [
            "/work/a:b",
            "/work/a:rw",
            "/work/a,readonly=false",
            "/work/a\nb",
            "relative/dir",
        ] {
            for place in ["outside", "inside", "work_dir"] {
                let lab = lab(r#"["PATH=/bin","PLAN_TOKEN=x"]"#);
                let mut agent = an_agent();
                match place {
                    "outside" => agent.mounts[0].outside = PathBuf::from(bad),
                    "inside" => agent.mounts[0].inside = PathBuf::from(bad),
                    _ => agent.work_dir = PathBuf::from(bad),
                }
                let failed = lab
                    .runtimes()
                    .open(Runtime::Podman)
                    .start_agent(&agent)
                    .err()
                    .expect("refused");
                assert!(
                    matches!(&failed, RuntimeError::MountNotAllowed { path } if path == bad),
                    "{bad} as {place}: {failed:?}"
                );
                assert!(
                    lab.logged().is_empty(),
                    "{bad}: the runtime was asked: {:?}",
                    lab.logged()
                );
            }
        }
    }
}
