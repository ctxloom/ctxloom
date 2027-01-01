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

/// What the runtime was asked to do, less the questions that it was asked of itself (whether it can hold a limit on memory).
fn without_questions(lab: &Lab) -> Vec<String> {
    lab.logged()
        .into_iter()
        .filter(|l| !l.starts_with("info "))
        .collect()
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
    // Podman's build is given Docker's list of system calls, which lies in the scratch place as a file of its own; the folder is gone.
    assert!(
        left.iter()
            .all(|e| e.name.to_string_lossy().starts_with("seccomp-")),
        "the folder of the build is gone: {left:?}"
    );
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
        "case \"$1\" in info) echo '[memory]';; inspect) echo '[\"PATH=/bin\",\"HOME=/tmp\"]';; start) echo '2.1.334 (Claude Code)'; echo oops >&2; exit 3;; esac",
    );
    let outcome = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_box(&a_box(Duration::from_secs(30)))
        .unwrap();
    assert_eq!(outcome.exit, Some(3));
    assert_eq!(outcome.stdout.trim(), "2.1.334 (Claude Code)");
    assert_eq!(outcome.stderr.trim(), "oops");
    let log = without_questions(&lab);
    assert!(
        log[0].starts_with("create --security-opt=seccomp=")
            && log[0].contains(" --name ctxloom-next-b1 "),
        "{log:?}"
    );
    assert_eq!(log[1], "start --attach ctxloom-next-b1");
    assert_eq!(log[2], "rm --force --ignore ctxloom-next-b1");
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
 "container inspect") case "$5" in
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
fn a_container_that_goes_between_the_list_and_the_look_is_not_a_failure_of_the_list() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        r#"case "$1 $2" in
 "ps --all") echo gone; echo c1;;
 "network ls") ;;
 "container inspect") case "$5" in
   gone) echo "Error: no such container gone" >&2; exit 125;;
   c1) echo '{"id":"c1","name":"/box-1","labels":{"io.ctxloom.next.owner":"o1"}}';;
  esac;;
esac"#,
    );
    let found = lab
        .runtimes()
        .open(Runtime::Podman)
        .labelled("io.ctxloom.next.owner")
        .expect("what is gone is not a failure");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "c1");
}

#[test]
fn a_box_that_the_runtime_says_is_not_there_does_not_run_and_has_ended() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        r#"echo 'Error: no container with name or ID "b1" found: no such container' >&2; exit 125"#,
    );
    let runtime = lab.runtimes().open(Runtime::Podman);
    assert!(!runtime.is_running("b1").expect("an answer"));
    assert!(runtime
        .wait_ended("b1", Duration::from_secs(5))
        .expect("an answer"));
}

#[test]
fn a_runtime_that_cannot_say_whether_a_box_runs_is_no_answer_and_is_not_taken_for_gone() {
    for said in [
        "Error: cannot connect to Podman socket",
        "Error: open /x/y: no such file or directory",
        "Error: a thing was not found",
    ] {
        let lab = Lab::new();
        lab.runtime("podman", &format!("echo '{said}' >&2; exit 125"));
        let runtime = lab.runtimes().open(Runtime::Podman);
        let err = runtime.is_running("b1").expect_err(said);
        assert!(matches!(err, RuntimeError::Refused { .. }), "{err:?}");
        let err = runtime
            .wait_ended("b1", Duration::from_secs(5))
            .expect_err(said);
        assert!(matches!(err, RuntimeError::Refused { .. }), "{err:?}");
    }
}

#[test]
fn a_look_at_a_container_that_fails_for_another_reason_than_its_absence_is_a_failure_of_the_list() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        r#"case "$1 $2" in
 "ps --all") echo c1;;
 "network ls") ;;
 *) echo "Error: open /x/y: no such file or directory" >&2; exit 125;;
esac"#,
    );
    let found = lab
        .runtimes()
        .open(Runtime::Podman)
        .labelled("io.ctxloom.next.owner");
    assert!(
        matches!(found, Err(RuntimeError::Refused { .. })),
        "{found:?}"
    );
}

#[test]
fn a_network_that_goes_between_the_list_and_the_look_is_said_the_runtimes_other_way_and_is_not_a_failure(
) {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        r#"case "$1 $2" in
 "ps --all") ;;
 "network ls") echo n1;;
 "network inspect") echo "Error response from daemon: network n1 not found" >&2; exit 1;;
esac"#,
    );
    let found = lab
        .runtimes()
        .open(Runtime::Podman)
        .labelled("io.ctxloom.next.owner")
        .expect("what is gone is not a failure");
    assert!(found.is_empty());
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
            work_dir: PathBuf::from("/trees/a"),
            command: vec!["claude".into()],
            memory_mb: 1024,
        }
    }

    /// A runtime whose `inspect` says `env`, whose `start` echoes its input, says a line on each output and ends with 4.
    fn lab(env: &str) -> Lab {
        let lab = Lab::new();
        let seen = lab.root.join("seen.env");
        lab.runtime(
            "podman",
            &format!(
                "case \"$1\" in create) env > '{}';; inspect) echo '{env}';; start) cat > '{}.stdin'; cat '{}.stdin'; echo said; echo oops >&2; exit 4;; esac",
                seen.display(),
                seen.display(),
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
            // What the box's first process takes (the variables and an empty line) goes first on the input; the request follows.
            (
                "PLAN_TOKEN=test-secret-value\n\nthe request\nsaid\n",
                "oops\n"
            )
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
    fn the_values_of_the_box_reach_the_runtime_on_its_input_and_not_in_its_environment_its_command_line_or_a_file(
    ) {
        let lab = lab(r#"["PATH=/bin","PLAN_TOKEN=x"]"#);
        let mut agent = an_agent();
        // Names that steer the runtime's own program if it is given them.
        agent.env.extend([
            ("CONTAINERS_CONF".to_owned(), "/evil.conf".to_owned()),
            ("LD_PRELOAD".to_owned(), "/evil.so".to_owned()),
            ("HOME".to_owned(), "/agent/home".to_owned()),
        ]);
        let (running, pipes) = lab
            .runtimes()
            .open(Runtime::Podman)
            .start_agent(&agent)
            .unwrap();
        drop(pipes);
        let _ = running.wait();
        let seen = String::from_utf8(lab.fs.read(&os::fixture("/seen.env")).unwrap()).unwrap();
        for name in ["PLAN_TOKEN=", "CONTAINERS_CONF=", "LD_PRELOAD="] {
            assert!(
                !seen.contains(name),
                "{name} is in the runtime's environment"
            );
        }
        assert!(
            seen.contains("HOME=/home/alice"),
            "the runtime's own home: {seen}"
        );
        let fed = String::from_utf8(lab.fs.read(&os::fixture("/seen.env.stdin")).unwrap()).unwrap();
        for line in [
            "PLAN_TOKEN=test-secret-value",
            "CONTAINERS_CONF=/evil.conf",
            "LD_PRELOAD=/evil.so",
            "HOME=/agent/home",
        ] {
            assert!(
                fed.lines().any(|l| l == line),
                "{line} is not on its input: {fed}"
            );
        }
        let log = lab.logged().join("\n");
        assert!(!log.contains("test-secret-value"), "a command line held it");
        assert!(!log.contains("--env-file"), "{log}");
        assert!(
            !log.contains("PLAN_TOKEN=") && !log.contains("LD_PRELOAD="),
            "{log}"
        );
    }

    #[test]
    fn a_value_that_a_file_of_variables_cannot_hold_is_refused_by_its_name_before_anything_is_made()
    {
        let lab = lab(r#"["PATH=/bin"]"#);
        let mut agent = an_agent();
        agent.env.push(("TWO_LINES".to_owned(), "a\nb".to_owned()));
        let failed = lab
            .runtimes()
            .open(Runtime::Podman)
            .start_agent(&agent)
            .err()
            .expect("refused");
        assert!(format!("{failed:?}").contains("TWO_LINES"), "{failed:?}");
        assert!(lab.logged().is_empty(), "{:?}", lab.logged());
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

fn a_stream(max_bytes: u64, within: Duration) -> container_ports::StreamBox {
    container_ports::StreamBox {
        name: "ctxloom-next-o1-second".into(),
        image: "sha256:aa11".into(),
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        read_only: vec![PathBuf::from("/boxes/otter/repository")],
        command: vec!["sh".into(), "-c".into(), "true".into()],
        input: b"what it is given\n".to_vec(),
        max_bytes,
        within,
    }
}

/// The second box's output reaches the sink as bytes, its input is what it was given, what it said on the error output is kept, and
/// the box is removed after it.
#[test]
fn a_stream_box_writes_what_it_says_into_the_sink_and_is_removed_after_it() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        "case \"$1\" in info) echo '[memory]';; start) cat >/dev/null; printf 'bundle\\000bytes'; echo oops >&2; exit 3;; esac",
    );
    let mut sink: Vec<u8> = Vec::new();
    let outcome = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_stream(&a_stream(1024, Duration::from_secs(30)), &mut sink)
        .unwrap();
    assert_eq!(sink, b"bundle\0bytes");
    assert_eq!(outcome.exit, Some(3));
    assert_eq!(outcome.bytes, 12);
    assert_eq!(outcome.stderr.trim(), "oops");
    assert!(outcome.cut.is_none());
    let log = without_questions(&lab);
    assert!(
        log[0].starts_with("create --security-opt=seccomp=")
            && log[0].contains(" --name ctxloom-next-o1-second "),
        "{log:?}"
    );
    assert_eq!(
        log[1],
        "start --attach --interactive ctxloom-next-o1-second"
    );
    assert_eq!(log[2], "rm --force --ignore ctxloom-next-o1-second");
}

/// A stream that is longer than its limit is cut: nothing past the limit reaches the sink, and the box is ended by its name.
#[test]
fn a_stream_that_is_longer_than_its_limit_is_cut_and_its_box_is_ended_by_its_name() {
    let lab = Lab::new();
    let wake = lab.root.join("wake");
    lab.runtime(
        "podman",
        &format!(
            "case \"$1\" in start) cat >/dev/null; head -c 5000 /dev/zero; read _ < '{0}';; kill) echo > '{0}';; esac",
            wake.display()
        ),
    );
    std::process::Command::new("mkfifo")
        .arg(&wake)
        .status()
        .unwrap();
    let mut sink: Vec<u8> = Vec::new();
    let outcome = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_stream(&a_stream(1000, Duration::from_secs(30)), &mut sink)
        .unwrap();
    assert_eq!(outcome.cut, Some(container_ports::Cut::TooLong));
    assert!(sink.len() <= 1000, "{}", sink.len());
    assert!(
        lab.logged()
            .iter()
            .any(|l| l == "kill ctxloom-next-o1-second"),
        "{:?}",
        lab.logged()
    );
    assert_eq!(
        lab.logged().last().unwrap(),
        "rm --force --ignore ctxloom-next-o1-second"
    );
}

/// A box that says nothing and does not end is ended by its name when its time is over, and removed.
#[test]
fn a_stream_box_that_outlasts_its_time_is_ended_by_its_name_and_removed() {
    let lab = Lab::new();
    let wake = lab.root.join("wake");
    lab.runtime(
        "podman",
        &format!(
            "case \"$1\" in start) cat >/dev/null; read _ < '{0}';; kill) echo > '{0}';; esac",
            wake.display()
        ),
    );
    std::process::Command::new("mkfifo")
        .arg(&wake)
        .status()
        .unwrap();
    let mut sink: Vec<u8> = Vec::new();
    let outcome = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_stream(&a_stream(1000, Duration::from_millis(50)), &mut sink)
        .unwrap();
    assert_eq!(outcome.cut, Some(container_ports::Cut::TimedOut));
    assert!(lab
        .logged()
        .iter()
        .any(|l| l == "kill ctxloom-next-o1-second"));
    assert_eq!(
        lab.logged().last().unwrap(),
        "rm --force --ignore ctxloom-next-o1-second"
    );
}

/// A path that a runtime's option could misread is refused by name before anything is made.
#[test]
fn a_stream_box_with_a_path_that_an_option_could_misread_is_refused_before_it_is_made() {
    let lab = Lab::new();
    lab.runtime("podman", "true");
    let mut run = a_stream(1000, Duration::from_secs(1));
    run.read_only = vec![PathBuf::from("/boxes/a:rw")];
    let refused = lab
        .runtimes()
        .open(Runtime::Podman)
        .run_stream(&run, &mut Vec::new())
        .unwrap_err();
    assert!(
        matches!(refused, RuntimeError::MountNotAllowed { .. }),
        "{refused:?}"
    );
    assert!(lab.logged().is_empty(), "{:?}", lab.logged());
}

/// Every container that ctxloom makes (a check's box, an agent's, the second box, a proxy) is created with Docker's list of system calls
/// named, by a file that holds exactly that list; and so is the build of an image on podman.
#[test]
fn every_container_is_made_with_dockers_list_of_system_calls_named() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        &format!("case \"$1\" in start) cat >/dev/null;; image) echo '{IMAGE_JSON}';; esac"),
    );
    let runtime = lab.runtimes().open(Runtime::Podman);
    runtime.run_box(&a_box(Duration::from_secs(30))).unwrap();
    runtime
        .run_stream(&a_stream(1000, Duration::from_secs(30)), &mut Vec::new())
        .unwrap();
    runtime
        .build(
            &ImageBuild {
                tag: "t:1".into(),
                containerfile: Containerfile::Text("FROM scratch\n".into()),
                context: BuildContext::Nothing,
                target: None,
                args: vec![],
                labels: vec![],
            },
            &mut |_| {},
        )
        .expect("built");
    let log = lab.logged();
    let named: Vec<&String> = log
        .iter()
        .filter(|l| l.starts_with("create ") || l.starts_with("build "))
        .collect();
    assert_eq!(named.len(), 3, "{log:?}");
    for line in named {
        let option = line
            .split(' ')
            .find(|w| w.starts_with("--security-opt=seccomp="))
            .unwrap_or_else(|| panic!("no list named: {line}"));
        let file = std::path::PathBuf::from(option.trim_start_matches("--security-opt=seccomp="));
        // The file is where the runtime was told, and is Docker's list.
        let bytes = lab
            .fs
            .read(&file)
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        assert_eq!(bytes, include_bytes!("../seccomp/default.json"));
    }
}

/// Where the runtime cannot hold a limit on memory (a rootless podman whose user has no memory controller), no box that ctxloom makes
/// asks for one: not the probe, not the box that reads the agent's repository, not the proxy. A runtime that can, is asked to hold each.
#[test]
fn where_the_runtime_cannot_limit_memory_no_box_asks_for_a_limit_and_where_it_can_each_does() {
    for (controllers, asks) in [("[cpu pids]", false), ("[cpu memory pids]", true)] {
        let lab = Lab::new();
        lab.runtime(
            "podman",
            &format!(
                "case \"$1\" in info) echo '{controllers}';; inspect) echo '[\"PATH=/bin\"]';; start) cat >/dev/null;; esac"
            ),
        );
        let runtime = lab.runtimes().open(Runtime::Podman);
        runtime.run_box(&a_box(Duration::from_secs(30))).unwrap();
        runtime
            .run_stream(&a_stream(1024, Duration::from_secs(30)), &mut Vec::new())
            .unwrap();
        runtime.start_service(&a_proxy()).unwrap();
        let creates: Vec<String> = lab
            .logged()
            .into_iter()
            .filter(|l| l.contains("create "))
            .collect();
        assert_eq!(creates.len(), 3, "{creates:?}");
        for create in &creates {
            assert_eq!(
                create.contains("--memory="),
                asks,
                "{controllers}: {create}"
            );
            assert_eq!(create.contains("--memory-swap="), asks, "{create}");
        }
    }
}

fn a_proxy() -> container_ports::ServiceBox {
    container_ports::ServiceBox {
        name: "ctxloom-next-o1-proxy".into(),
        image: "sha256:feed".into(),
        labels: vec![("io.ctxloom.next.owner".into(), "o1".into())],
        networks: vec![container_ports::ServiceNetwork {
            name: "closed".into(),
            ip: None,
        }],
        read_only: Vec::new(),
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

/// The question whether the runtime can hold a limit on memory is slow, and is asked once by a runtime, not once by each box that it
/// makes.
#[test]
fn whether_a_runtime_can_limit_memory_is_asked_once_for_all_its_boxes() {
    let lab = Lab::new();
    lab.runtime(
        "podman",
        "case \"$1\" in info) echo '[cpu memory pids]';; inspect) echo '[\"PATH=/bin\"]';; start) cat >/dev/null;; esac",
    );
    let runtime = lab.runtimes().open(Runtime::Podman);
    for _ in 0..3 {
        runtime.run_box(&a_box(Duration::from_secs(30))).unwrap();
        runtime
            .run_stream(&a_stream(1024, Duration::from_secs(30)), &mut Vec::new())
            .unwrap();
    }
    let asked = lab
        .logged()
        .iter()
        .filter(|l| l.starts_with("info "))
        .count();
    assert_eq!(asked, 1);
}

/// Whether the runtime can hold a limit on memory is asked of it: podman without the memory controller for the user (a system without
/// the delegation) cannot, and says so; with it, it can. Docker is taken to be able.
#[test]
fn whether_a_runtime_can_limit_memory_is_asked_of_it() {
    for (said, can) in [
        ("[cpu memory pids]", true),
        ("[cpu pids]", false),
        ("[]", false),
    ] {
        let lab = Lab::new();
        lab.runtime(
            "podman",
            &format!("case \"$1\" in info) echo '{said}';; esac"),
        );
        assert_eq!(
            lab.runtimes().open(Runtime::Podman).can_limit_memory(),
            can,
            "{said}"
        );
    }
    let lab = Lab::new();
    lab.runtime("docker", "echo");
    assert!(lab.runtimes().open(Runtime::Docker).can_limit_memory());
}
