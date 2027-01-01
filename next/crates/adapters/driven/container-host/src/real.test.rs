//! The runtime itself, not a stand-in: what a podman whose own `containers.conf` says that the person's environment and proxy variables
//! go into every box puts into a box that ctxloom makes. It makes a real box and a real network, each labelled with the owner of this
//! test alone, and takes them away again by that owner; nothing else of the machine is listed, changed or removed. Run by hand:
//!
//! `NEXT_REAL_CONTAINERS=1 just next-test -p container-host --run-ignored only real_podman`

#![allow(
    clippy::disallowed_methods,
    reason = "a probe of the real runtime: its commands and its own configuration file are its own"
)]

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use container_ports::{
    AgentBox, BoxNetwork, BoxRun, ClosedNetwork, ContainerRuntime, NetworkKind, NetworkMake,
    Runtime, LABEL_OWNER,
};
use file_system::Fs;
use process_env::EnvSnapshot;
use test_dir::TestDir;

use crate::exec::Program;
use crate::runtime_cli::CliRuntime;

/// The image of the box: Debian, as ctxloom's own base has it; it is only run from, never changed or removed.
const IMAGE: &str = "docker.io/library/debian:trixie-slim";
const SECRET: &str = "TEST_SECRET_FROM_THE_OUTSIDE";
const SECRET_VALUE: &str = "test-secret-5c2e91";
const PROXY_VALUE: &str = "http://outside.invalid:3128";

fn asked() -> bool {
    std::env::var_os("NEXT_REAL_CONTAINERS").is_some()
}

fn podman_has_the_image() -> bool {
    Command::new("podman")
        .args(["image", "exists", IMAGE])
        .status()
        .is_ok_and(|s| s.success())
}

/// The machine's variable; for `HOME`, `NEXT_REAL_PODMAN_HOME` first, so that a run can have a storage of its own.
fn real(var: &str) -> String {
    if var == "HOME" {
        if let Ok(home) = std::env::var("NEXT_REAL_PODMAN_HOME") {
            return home;
        }
    }
    std::env::var(var).unwrap_or_default()
}

/// What `podman` of this test is given: what it needs to find itself, its own configuration directory, and what the person's shell
/// would hold (a made-up secret and the proxy variables, upper and lower case).
fn outside(config: &Path) -> Vec<(String, String)> {
    let config = config.display().to_string();
    [
        ("PATH", real("PATH")),
        ("HOME", real("HOME")),
        ("XDG_RUNTIME_DIR", real("XDG_RUNTIME_DIR")),
        ("XDG_CONFIG_HOME", config),
        (SECRET, SECRET_VALUE.to_owned()),
        ("HTTP_PROXY", PROXY_VALUE.to_owned()),
        ("http_proxy", PROXY_VALUE.to_owned()),
        ("HTTPS_PROXY", PROXY_VALUE.to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

struct Lab {
    _dir: TestDir,
    config: PathBuf,
    owner: String,
}

impl Lab {
    fn new() -> Lab {
        let dir = TestDir::new("container-host-real-env");
        let config = dir.path().join("config");
        std::fs::create_dir_all(config.join("containers")).expect("a directory");
        std::fs::write(
            config.join("containers/containers.conf"),
            "[containers]\nenv_host = true\nhttp_proxy = true\n",
        )
        .expect("the configuration");
        Lab {
            owner: format!("env-test-{}", std::process::id()),
            config,
            _dir: dir,
        }
    }

    fn runtime(&self) -> CliRuntime {
        let fs: Arc<dyn Fs> =
            Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("the file system"));
        let program = Program::new(
            Runtime::Podman,
            PathBuf::from("/usr/bin/podman"),
            &EnvSnapshot::of(Vec::<(String, String)>::new()),
        )
        .with_env(
            &outside(&self.config)
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect::<Vec<_>>(),
        );
        CliRuntime::new(program, fs, self._dir.path().join("scratch"))
    }

    fn labels(&self) -> Vec<(String, String)> {
        vec![(LABEL_OWNER.to_owned(), self.owner.clone())]
    }

    /// Whatever carries this test's owner, taken away: nothing else.
    fn clear(&self) {
        let runtime = self.runtime();
        let mine = runtime.labelled(LABEL_OWNER).unwrap_or_default();
        for thing in mine.iter().filter(|t| t.owner == self.owner) {
            let _ = runtime.remove(thing);
        }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.clear();
    }
}

#[test]
#[ignore = "makes a real box and network of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_a_variable_of_the_outside_is_in_no_box_though_the_runtimes_own_configuration_says_it_is(
) {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();

    // The control: the same runtime, the same configuration and the same outside, asked for nothing. If the secret is not in this box the
    // test proves nothing, and says so.
    let control = Command::new("podman")
        .args(["run", "--rm", "--network=none", "--label"])
        .arg(format!("{LABEL_OWNER}={}", lab.owner))
        .arg(IMAGE)
        .arg("env")
        .env_clear()
        .envs(outside(&lab.config))
        .output()
        .expect("podman");
    let said = String::from_utf8_lossy(&control.stdout).into_owned();
    assert!(
        said.contains(SECRET) && said.contains("HTTP_PROXY"),
        "the configuration did not put the outside into a box of its own: nothing is shown ({said})"
    );

    // A box of ctxloom's, by the one-time command.
    let run = BoxRun {
        name: format!("ctxloom-next-{}-run", lab.owner),
        image: IMAGE.to_owned(),
        network: BoxNetwork::Nothing,
        host_name: false,
        command: vec!["env".to_owned()],
        labels: lab.labels(),
        wait: Duration::from_secs(60),
    };
    let outcome = runtime.run_box(&run).expect("the box ran");
    assert_eq!(outcome.exit, Some(0), "{}", outcome.stderr);
    assert_clean(&outcome.stdout);

    // An agent's box: the one that people use, with what ctxloom gives it and nothing else.
    let made = runtime
        .make_network(&NetworkMake {
            name: format!("ctxloom-next-{}-in", lab.owner),
            labels: lab.labels(),
            subnet: None,
            kind: NetworkKind::Closed,
        })
        .expect("a network");
    let agent = AgentBox {
        name: format!("ctxloom-next-{}-agent", lab.owner),
        image: IMAGE.to_owned(),
        network: ClosedNetwork::of(&made).expect("a closed network"),
        labels: lab.labels(),
        mounts: Vec::new(),
        env: vec![("GIVEN_BY_CTXLOOM".to_owned(), "given".to_owned())],
        work_dir: PathBuf::from("/"),
        command: vec!["env".to_owned()],
        memory_mb: 1024,
    };
    let (running, mut pipes) = runtime.start_agent(&agent).expect("the agent's box");
    drop(pipes.stdin);
    let mut out = String::new();
    pipes.stdout.read_to_string(&mut out).expect("its output");
    running.wait().expect("its end");
    assert_clean(&out);
    assert!(
        out.contains("GIVEN_BY_CTXLOOM=given"),
        "what ctxloom gave is there: {out}"
    );
}

fn assert_clean(said: &str) {
    assert!(
        !said.contains(SECRET) && !said.contains(SECRET_VALUE),
        "a secret of the outside is in the box: {said}"
    );
    assert!(
        !said.to_ascii_lowercase().contains("proxy") && !said.contains(PROXY_VALUE),
        "a proxy variable of the outside is in the box: {said}"
    );
}

/// Every file under `dir` that holds `needle`, links not followed and what cannot be read passed over. The layers (`overlay`) are not
/// looked at: a box's settings are in its own directory and in the database, and the layers are of the image.
fn holding(dir: &Path, needle: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if path.file_name().is_some_and(|n| n == "overlay") {
                continue;
            }
            holding(&path, needle, found);
        } else if kind.is_file()
            && std::fs::read(&path).is_ok_and(|bytes| {
                bytes
                    .windows(needle.len())
                    .any(|window| window == needle.as_bytes())
            })
        {
            found.push(path);
        }
    }
}

#[test]
#[ignore = "makes a real box of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_the_value_of_a_variable_is_nowhere_in_the_runtimes_storage_nor_in_inspect_while_the_box_lives_and_is_in_the_programs_environment(
) {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let login = format!("test-login-{}-7d41c", std::process::id());
    let made = runtime
        .make_network(&NetworkMake {
            name: format!("ctxloom-next-{}-in", lab.owner),
            labels: lab.labels(),
            subnet: None,
            kind: NetworkKind::Closed,
        })
        .expect("a network");
    let agent = AgentBox {
        name: format!("ctxloom-next-{}-agent", lab.owner),
        image: IMAGE.to_owned(),
        network: ClosedNetwork::of(&made).expect("a closed network"),
        labels: lab.labels(),
        mounts: Vec::new(),
        env: vec![
            ("PLAN_TOKEN".to_owned(), login.clone()),
            ("A_ROLE_VARIABLE".to_owned(), "with a space".to_owned()),
        ],
        work_dir: PathBuf::from("/"),
        // The program: it shows its environment, says it is ready, and then reads the request from its input.
        command: [
            "sh",
            "-c",
            "env; echo READY; read request; echo got:$request",
        ]
        .map(str::to_owned)
        .to_vec(),
        memory_mb: 1024,
    };
    let (running, mut pipes) = runtime.start_agent(&agent).expect("the agent's box");

    // Alive and waiting for its request: what the runtime keeps of the box is looked at now.
    let mut said = String::new();
    let mut byte = [0_u8; 1];
    while !said.ends_with("READY\n") {
        assert_eq!(
            pipes.stdout.read(&mut byte).expect("its output"),
            1,
            "{said}"
        );
        said.push(char::from(byte[0]));
    }
    assert!(
        said.lines().any(|l| l == format!("PLAN_TOKEN={login}")),
        "the program has its variable: {said}"
    );
    assert!(
        said.lines().any(|l| l == "A_ROLE_VARIABLE=with a space"),
        "{said}"
    );
    let inspect = Command::new("podman")
        .args(["inspect", &agent.name])
        .env_clear()
        .envs(outside(&lab.config))
        .output()
        .expect("podman");
    assert!(inspect.status.success());
    assert!(
        !String::from_utf8_lossy(&inspect.stdout).contains(&login),
        "podman inspect shows the value"
    );
    let info = Command::new("podman")
        .args(["info", "--format", "{{.Store.GraphRoot}}"])
        .env_clear()
        .envs(outside(&lab.config))
        .output()
        .expect("podman");
    let root = PathBuf::from(String::from_utf8_lossy(&info.stdout).trim());
    assert!(root.is_dir(), "the storage: {root:?}");
    let mut found = Vec::new();
    holding(&root, &login, &mut found);
    assert!(found.is_empty(), "the storage holds the value: {found:?}");

    // The request on its input goes on to the program as it is.
    pipes
        .stdin
        .write_all(b"the request\n")
        .expect("the request");
    drop(pipes.stdin);
    let mut rest = String::new();
    pipes.stdout.read_to_string(&mut rest).expect("its output");
    running.wait().expect("its end");
    assert!(rest.contains("got:the request"), "{rest}");
}

#[test]
#[ignore = "makes a real box of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_the_end_of_a_box_is_waited_for_and_heard_when_it_comes_and_a_box_that_is_not_there_has_ended(
) {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let made = runtime
        .make_network(&NetworkMake {
            name: format!("ctxloom-next-{}-in", lab.owner),
            labels: lab.labels(),
            subnet: None,
            kind: NetworkKind::Closed,
        })
        .expect("a network");
    let agent = AgentBox {
        name: format!("ctxloom-next-{}-agent", lab.owner),
        image: IMAGE.to_owned(),
        network: ClosedNetwork::of(&made).expect("a closed network"),
        labels: lab.labels(),
        mounts: Vec::new(),
        env: Vec::new(),
        work_dir: PathBuf::from("/"),
        command: ["sleep", "3"].map(str::to_owned).to_vec(),
        memory_mb: 1024,
    };
    let (running, _pipes) = runtime.start_agent(&agent).expect("the agent's box");
    // The runtime's own wait returns at once for a box that is made and not yet started, which the start of an attached box is for a
    // moment: the test waits for it to run before it asks what a wait of a running box does.
    for _ in 0..200 {
        if runtime.is_running(&agent.name).expect("a look") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Still running: the wait runs out and says so, in about the time that it was given.
    let began = std::time::Instant::now();
    assert!(!runtime
        .wait_ended(&agent.name, Duration::from_secs(1))
        .expect("a wait"));
    assert!(began.elapsed() >= Duration::from_millis(900));
    // Ended: heard when it comes, long before the time that was given.
    let began = std::time::Instant::now();
    assert!(runtime
        .wait_ended(&agent.name, Duration::from_secs(60))
        .expect("a wait"));
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
    running.wait().expect("its end");
    // A box that is not there has ended.
    assert!(runtime
        .wait_ended("ctxloom-next-no-such-box", Duration::from_secs(5))
        .expect("a wait"));
}

#[test]
#[ignore = "makes a real box and network of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_an_agents_output_reaches_the_attached_streams_and_the_runtime_keeps_no_log_of_it_and_a_box_that_is_not_there_does_not_run(
) {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let made = runtime
        .make_network(&NetworkMake {
            name: format!("ctxloom-next-{}-in", lab.owner),
            labels: lab.labels(),
            subnet: None,
            kind: NetworkKind::Closed,
        })
        .expect("a network");
    let agent = AgentBox {
        name: format!("ctxloom-next-{}-agent", lab.owner),
        image: IMAGE.to_owned(),
        network: ClosedNetwork::of(&made).expect("a closed network"),
        labels: lab.labels(),
        mounts: Vec::new(),
        env: Vec::new(),
        work_dir: PathBuf::from("/"),
        command: ["sh", "-c", "echo said-out; echo said-err >&2; sleep 2"]
            .map(str::to_owned)
            .to_vec(),
        memory_mb: 1024,
    };
    let (running, mut pipes) = runtime.start_agent(&agent).expect("the agent's box");
    drop(pipes.stdin);
    let (mut out, mut err) = (String::new(), String::new());
    pipes.stdout.read_to_string(&mut out).expect("its output");
    pipes.stderr.read_to_string(&mut err).expect("its errors");
    assert!(out.contains("said-out"), "{out:?}");
    assert!(err.contains("said-err"), "{err:?}");
    // The box still exists (it is removed by its wait): what it said is in no log of the runtime.
    let kept = runtime.logs(&agent.name).unwrap_or_default();
    assert!(!kept.contains("said-"), "the runtime kept {kept:?}");
    running.wait().expect("its end");
    // Removed: a look says it does not run, and does not fail.
    assert!(!runtime.is_running(&agent.name).expect("a look"));
}

// ---- the wall of a box that is made: Docker's list of system calls, the memory, the temporary directories

/// What an agent's box of ctxloom's says and how it ended, for a script run in it on a closed network.
struct Ran {
    exit: Option<i32>,
    said: String,
    out_of_memory: bool,
}

fn in_agent(
    runtime: &CliRuntime,
    lab: &Lab,
    network: &ClosedNetwork,
    (image, memory_mb): (&str, u32),
    script: &str,
) -> Ran {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let agent = AgentBox {
        name: format!("ctxloom-next-{}-a{n}-agent", lab.owner),
        image: image.to_owned(),
        network: network.clone(),
        labels: lab.labels(),
        mounts: Vec::new(),
        env: Vec::new(),
        work_dir: PathBuf::from("/"),
        command: vec!["sh".to_owned(), "-c".to_owned(), script.to_owned()],
        memory_mb,
    };
    let (running, mut pipes) = runtime.start_agent(&agent).expect("the agent's box");
    drop(pipes.stdin);
    let mut said = String::new();
    pipes.stdout.read_to_string(&mut said).expect("its output");
    let exit = running.wait().expect("its end");
    Ran {
        exit,
        said,
        out_of_memory: running.out_of_memory(),
    }
}

/// The same script in a box that is made as a person would make one by hand, without the list: what has to succeed for the attempt to
/// mean anything.
fn by_hand(lab: &Lab, script: &str) -> Option<i32> {
    Command::new("podman")
        .args([
            "run",
            "--rm",
            "--network=none",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--userns=keep-id",
            "--label",
        ])
        .arg(format!("{LABEL_OWNER}={}", lab.owner))
        .arg(IMAGE)
        .args(["sh", "-c", script])
        .env_clear()
        .envs(outside(&lab.config))
        .output()
        .expect("podman")
        .status
        .code()
}

fn a_closed_network(runtime: &CliRuntime, lab: &Lab) -> ClosedNetwork {
    let made = runtime
        .make_network(&NetworkMake {
            name: format!("ctxloom-next-{}-in", lab.owner),
            labels: lab.labels(),
            subnet: None,
            kind: NetworkKind::Closed,
        })
        .expect("a network");
    ClosedNetwork::of(&made).expect("a closed network")
}

/// What podman's own list lets through and Docker's does not (a new namespace, a mount in it, a socket of the kernel's encryption) fails
/// in a box of ctxloom's and succeeds by hand; a program that writes a file and ends succeeds; an attempt by UDP and one by ICMP, out of a
/// box on a closed network, end in no answer.
#[test]
#[ignore = "makes real boxes of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_what_dockers_list_refuses_does_not_succeed_in_a_box_and_does_by_hand_and_udp_and_icmp_reach_nothing(
) {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let network = a_closed_network(&runtime, &lab);
    let udp = r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_DGRAM, 0) or exit 2; send(S, "x", 0, pack_sockaddr_in(53, inet_aton("8.8.8.8"))) or exit 1'"#;
    let icmp_raw = r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_RAW, 1) or exit 1'"#;
    let icmp_ping = r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_DGRAM, 1) or exit 2; send(S, "\x08\x00\xf7\xff\x00\x00\x00\x00", 0, pack_sockaddr_in(0, inet_aton("8.8.8.8"))) or exit 1'"#;
    let rows: [(&str, &str, bool); 7] = [
        ("makes a namespace for users", "unshare -U true", false),
        (
            "mounts a directory",
            "unshare -Urm sh -c 'mount -t tmpfs none /mnt'",
            false,
        ),
        (
            "opens a socket to the kernel's encryption",
            r#"perl -e 'use Socket; socket(S, 38, SOCK_SEQPACKET, 0) or exit 1'"#,
            false,
        ),
        (
            "starts a program that writes a file and exits",
            "echo ok > /tmp/ok && cat /tmp/ok",
            true,
        ),
        ("sends by UDP", udp, false),
        ("opens a raw socket for ICMP", icmp_raw, false),
        ("sends an ICMP echo", icmp_ping, false),
    ];
    for (row, script, succeeds) in rows {
        let ran = in_agent(&runtime, &lab, &network, (IMAGE, 1024), script);
        assert_eq!(
            ran.exit == Some(0),
            succeeds,
            "{row}: {ran_exit:?} {}",
            ran.said,
            ran_exit = ran.exit
        );
    }
    // The control: by hand, without the list, the namespace and the mount and the socket succeed, so that the refusals above are the list's.
    for script in [
        "unshare -U true",
        "unshare -Urm sh -c 'mount -t tmpfs none /mnt'",
        r#"perl -e 'use Socket; socket(S, 38, SOCK_SEQPACKET, 0) or exit 1'"#,
    ] {
        assert_eq!(by_hand(&lab, script), Some(0), "{script}");
    }
}

/// A program of the box that wants more than the box may have is ended and the box goes on; when it is the agent that is ended, the box
/// says that the memory ran out.
#[test]
#[ignore = "makes real boxes of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_a_program_that_wants_more_memory_than_the_box_has_is_ended_and_the_box_goes_on() {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let network = a_closed_network(&runtime, &lab);
    // A program that fills 600 MB in a box of 256: the program is ended, the shell that started it goes on.
    let ran = in_agent(
        &runtime,
        &lab,
        &network,
        (IMAGE, 256),
        r#"perl -e '$x = "a" x 600000000'; echo after"#,
    );
    assert_eq!(ran.exit, Some(0), "{}", ran.said);
    assert!(ran.said.contains("after"), "the box went on: {}", ran.said);
    // The runtime says that a program of the box was ended; the box itself ended well, and it is the end that the person is told of.
    assert!(
        ran.out_of_memory,
        "the runtime does not say that a program was ended for memory"
    );
    // The same as the box's own program: it is the agent that is ended, and the runtime says why.
    let ran = in_agent(
        &runtime,
        &lab,
        &network,
        (IMAGE, 256),
        r#"exec perl -e '$x = "a" x 600000000'"#,
    );
    assert_ne!(ran.exit, Some(0), "{}", ran.said);
    assert!(
        ran.out_of_memory,
        "the runtime does not say that the memory ran out: {ran_exit:?}",
        ran_exit = ran.exit
    );
    // `/tmp` has a size, and a fill of it is refused at its size.
    let ran = in_agent(
        &runtime,
        &lab,
        &network,
        (IMAGE, 4096),
        "dd if=/dev/zero of=/tmp/big bs=1M count=1500 2>/dev/null; echo $?",
    );
    assert!(!ran.said.trim().ends_with('0'), "{}", ran.said);
}

/// What the image has in a temporary directory is not there; what it has elsewhere is; and the box can write in `/tmp`.
#[test]
#[ignore = "makes a real image and boxes of its own: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_podman_what_the_image_has_in_a_temporary_directory_is_not_in_the_box() {
    if !asked() || !podman_has_the_image() {
        return;
    }
    let lab = Lab::new();
    let runtime = lab.runtime();
    let network = a_closed_network(&runtime, &lab);
    let tag = format!("localhost/leaf-seeded-{}:1", std::process::id());
    let mut build = Command::new("podman")
        .args(["build", "--quiet", "--tag", &tag, "--label"])
        .arg(format!("{LABEL_OWNER}={}", lab.owner))
        .args(["-f", "-", "/"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .env_clear()
        .envs(outside(&lab.config))
        .spawn()
        .expect("podman");
    build
        .stdin
        .take()
        .unwrap()
        .write_all(
            format!("FROM {IMAGE}\nRUN mkdir -p /opt && touch /tmp/seed.txt /var/tmp/seed.txt /opt/seed.txt\n").as_bytes(),
        )
        .unwrap();
    assert!(build.wait().unwrap().success());
    let ran = in_agent(
        &runtime,
        &lab,
        &network,
        (&tag, 1024),
        "test -e /opt/seed.txt && ! test -e /tmp/seed.txt && ! test -e /var/tmp/seed.txt && echo written > /tmp/new && cat /tmp/new",
    );
    // The control: as podman makes a read-only box by itself, the image's files are copied into the temporary directories.
    let by_itself = Command::new("podman")
        .args([
            "run",
            "--rm",
            "--read-only",
            "--network=none",
            &tag,
            "test",
            "-e",
            "/tmp/seed.txt",
        ])
        .env_clear()
        .envs(outside(&lab.config))
        .status()
        .expect("podman");
    let _ = Command::new("podman")
        .args(["rmi", "--force", &tag])
        .env_clear()
        .envs(outside(&lab.config))
        .output();
    assert_eq!(ran.exit, Some(0), "{}", ran.said);
    assert!(ran.said.contains("written"), "{}", ran.said);
    assert!(
        by_itself.success(),
        "without the switch the image's file is copied in: the test shows nothing"
    );
}
