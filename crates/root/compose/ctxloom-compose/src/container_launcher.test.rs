//! A child's launch becomes a validated container: the engine is asked to
//! create it from the spec's argv, then to start it attached, and a launch
//! that is no child's, or has no directory to work in, starts nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use container_runtime::{Cli, Ids, Ownership};
use file_system::Fs as _;
use isolation_ports::FakeTree;
use library::write::scaffold::PRIVATE_STATE_PATTERNS;
use run_ports::{
    Exit, Launch, LaunchAt, LaunchFailure, LaunchKind, Limits, PipedProcess, RunnerLauncher,
    Running, Stdio, TurnCommand, TurnOutput,
};

use super::{errmsg, ContainerHost, ContainerHosts, ContainerLauncher};
use crate::mount_selection::{MountSelection, SensitiveNames};

const HOME: &str = "/h/.ctxloom";

/// Records each command; a creation succeeds, a piped start is the end of
/// what a test judges and is refused with the command it was given.
#[derive(Default)]
struct Recording(Mutex<Vec<TurnCommand>>);

struct Finished;

impl Running for Finished {
    fn pid(&self) -> u32 {
        1
    }

    fn finish(self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        Ok(TurnOutput {
            exit: Exit {
                code: Some(0),
                signal: None,
            },
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
            drain_incomplete: false,
        })
    }
}

impl RunnerLauncher for Recording {
    fn launch(&self, command: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        self.0.lock().unwrap().push(command.clone());
        Ok(Box::new(Finished))
    }

    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a child starts piped")
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        self.0.lock().unwrap().push(command.clone());
        Err(LaunchFailure {
            deterministic: true,
            detail: "recorded".to_string(),
        })
    }
}

/// A recording launcher whose piped start succeeds, with a child that has
/// already ended.
#[derive(Default)]
struct Hosting(Recording);

impl RunnerLauncher for Hosting {
    fn launch(
        &self,
        command: &TurnCommand,
        limits: &Limits,
    ) -> Result<Box<dyn Running>, LaunchFailure> {
        self.0.launch(command, limits)
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.0.launch_terminal(command)
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        self.0 .0.lock().unwrap().push(command.clone());
        Ok(PipedProcess::never_started("ended"))
    }
}

/// Dropping a child's handle removes its container by name, so none is left behind.
#[test]
fn a_childs_container_is_removed_by_name_when_its_handle_is_let_go() {
    let inner = Arc::new(Hosting::default());
    let launcher = launcher_over(inner.clone());
    let started = launcher.start_child(&child(Some("/w/p"))).expect("a child");
    let before = inner.0 .0.lock().unwrap().len();
    drop(started);
    let commands = inner.0 .0.lock().unwrap().clone();
    assert_eq!(commands.len(), before + 1, "{commands:?}");
    assert_eq!(commands[before].args, ["rm", "-f", "ctxloom-kid-r1"]);
}

/// A container is removed only once when the child is waited for and then dropped.
#[test]
fn a_childs_container_is_removed_once_when_it_is_waited_for_and_then_let_go() {
    let inner = Arc::new(Hosting::default());
    let started = launcher_over(inner.clone())
        .start_child(&child(Some("/w/p")))
        .expect("a child");
    started.process.wait().expect("waited");
    drop(started);
    let removals = inner
        .0
         .0
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.args.first().map(String::as_str) == Some("rm"))
        .count();
    assert_eq!(removals, 1);
}

fn launcher(inner: &Arc<Recording>) -> ContainerLauncher {
    launcher_over(inner.clone())
}

fn launcher_over(inner: Arc<dyn RunnerLauncher>) -> ContainerLauncher {
    launcher_with_tree(inner, |tree| tree)
}

fn launcher_with_tree(
    inner: Arc<dyn RunnerLauncher>,
    more: impl FnOnce(FakeTree) -> FakeTree,
) -> ContainerLauncher {
    let mut tree = FakeTree::new()
        .dir("/w/p/.git/hooks")
        .dir("/w/p/.ctxloom")
        .file(SECRET, "")
        .dir(SESSION_HOME);
    for pattern in PRIVATE_STATE_PATTERNS {
        tree = match pattern.strip_prefix('/') {
            Some("project-id") => tree.file("/w/p/.ctxloom/project-id", "calm-otter"),
            Some(name) => tree.dir(&format!("/w/p/.ctxloom/{name}")),
            None => tree.file("/w/p/.ctxloom/x.lock", ""),
        };
    }
    let tree = more(tree);
    ContainerLauncher::new(
        inner,
        MountSelection::new(
            Path::new(HOME),
            SensitiveNames {
                store_file: "ctxloom.db",
                keys_dir: "keys",
            },
            Arc::new(tree),
        ),
        ContainerHost {
            cli: Cli::Podman,
            ownership: Ownership::Rootless,
            user: Ids {
                uid: 1000,
                gid: 1000,
            },
            selinux_enforcing: false,
            program: "/usr/bin/podman".to_string(),
            // As the probe records them: the engine CLI's own `PATH` too.
            env: BTreeMap::from([
                ("PATH".to_string(), "/engine/bin".to_string()),
                ("XDG_RUNTIME_DIR".to_string(), "/run/user/1000".to_string()),
            ]),
            image: "localhost/engine:1".to_string(),
        },
        Path::new(HOME),
    )
}

fn child(cwd: Option<&str>) -> Launch {
    let mut launch = Launch::new(
        LaunchKind::Child,
        "opencode",
        Stdio::Acp,
        TurnCommand {
            program: "/host/bin/opencode".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::from([("SECRET".to_string(), "do-not-argv".to_string())]),
            stdin: Vec::new(),
            cwd: cwd.map(str::to_string),
        },
    );
    launch.at = LaunchAt {
        harp: "kid".to_string(),
        run: "r1".to_string(),
        ..LaunchAt::default()
    };
    launch
}

/// A child's container is created from its validated spec, then started attached, and a failed start removes what was created.
#[test]
fn a_child_is_created_from_its_validated_spec_then_started_attached() {
    let inner = Arc::new(Recording::default());
    let started = launcher(&inner).start_child(&child(Some("/w/p")));
    assert_eq!(started.unwrap_err().detail, "recorded");
    let commands = inner.0.lock().unwrap().clone();
    // A start that fails takes the container it created with it.
    assert_eq!(commands.len(), 3);
    assert_eq!(commands[2].args, ["rm", "-f", "ctxloom-kid-r1"]);
    let create = &commands[0];
    assert_eq!(create.program, "/usr/bin/podman");
    assert_eq!(create.args[0], "create");
    assert_eq!(create.args.last().map(String::as_str), Some("acp"));
    assert!(
        create.args.contains(&"opencode".to_string()),
        "the image's program"
    );
    assert!(create.args.contains(&"localhost/engine:1".to_string()));
    assert_eq!(
        commands[1].args,
        ["start", "--attach", "--interactive", "ctxloom-kid-r1"]
    );
}

/// The child's environment values go to the engine CLI's environment and never into the visible argv.
#[test]
fn an_environment_value_is_given_to_the_engine_and_never_to_the_argv() {
    let inner = Arc::new(Recording::default());
    let _ = launcher(&inner).start_child(&child(Some("/w/p")));
    let commands = inner.0.lock().unwrap().clone();
    assert_eq!(commands[0].env["SECRET"], "do-not-argv");
    assert_eq!(commands[0].env["XDG_RUNTIME_DIR"], "/run/user/1000");
    assert!(commands[0]
        .args
        .iter()
        .all(|arg| !arg.contains("do-not-argv")));
}

struct NoEngine;

impl ContainerHosts for NoEngine {
    fn host_for(&self, _engine: &str, _project: &str) -> Result<ContainerHost, String> {
        Err(errmsg::NO_ENGINE.to_string())
    }
}

/// With no container engine a child is refused deterministically and nothing falls back to starting on the host.
#[test]
fn a_child_whose_engine_cannot_be_found_starts_nothing_on_the_host() {
    let inner = Arc::new(Recording::default());
    let launcher = ContainerLauncher::new(
        inner.clone(),
        MountSelection::new(
            Path::new(HOME),
            SensitiveNames {
                store_file: "ctxloom.db",
                keys_dir: "keys",
            },
            Arc::new(FakeTree::new()),
        ),
        NoEngine,
        Path::new(HOME),
    );
    let refused = launcher.start_child(&child(Some("/w/p"))).unwrap_err();
    assert_eq!(refused.detail, errmsg::NO_ENGINE);
    assert!(refused.deterministic);
    assert!(inner.0.lock().unwrap().is_empty());
}

/// A child with no working directory has no project to contain, so nothing starts.
#[test]
fn a_child_with_no_directory_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let refused = launcher(&inner).start_child(&child(None)).unwrap_err();
    assert_eq!(refused.detail, errmsg::NO_PROJECT);
    assert!(inner.0.lock().unwrap().is_empty());
}

/// Only a child launch is containerised; any other launch kind is refused and starts nothing.
#[test]
fn a_launch_that_is_no_childs_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch.kind = LaunchKind::OneShot;
    let refused = launcher(&inner).start_child(&launch).unwrap_err();
    assert_eq!(refused.detail, errmsg::NOT_A_CHILD);
    assert!(inner.0.lock().unwrap().is_empty());
}

/// A child naming a variable the engine CLI itself uses would collide with it, so the launch is refused.
#[test]
fn a_child_naming_a_variable_of_the_engines_own_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch
        .env
        .insert("XDG_RUNTIME_DIR".to_string(), "/elsewhere".to_string());
    let refused = launcher(&inner).start_child(&launch).unwrap_err();
    assert_eq!(refused.detail, errmsg::ENV_COLLIDES);
    assert!(inner.0.lock().unwrap().is_empty());
}

/// A child's HOME and similar path variables are passed as literal `-e` arguments to the create, never through the engine CLI's own environment.
#[test]
fn a_childs_path_variables_are_literals_in_the_create_and_not_the_engines_environment() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch.env.insert("HOME".to_string(), "/w/p/.h".to_string());
    launcher(&inner).start_child(&launch).ok();
    let commands = inner.0.lock().unwrap().clone();
    let create = &commands[0].args;
    let at = create
        .iter()
        .position(|a| a == "HOME=/w/p/.h")
        .expect("a literal");
    assert_eq!(create[at - 1], "-e");
    assert!(!commands[0].env.contains_key("HOME"));
}

/// A child's PATH names host directories, so it is neither a collision nor passed to the container; the engine CLI keeps the PATH it was probed with and the image supplies its own.
#[test]
fn a_childs_path_is_neither_a_collision_nor_given_to_its_container() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch
        .env
        .insert("PATH".to_string(), "/host/dir:/usr/bin".to_string());
    launcher(&inner).start_child(&launch).ok();
    let commands = inner.0.lock().unwrap().clone();
    assert!(!commands.is_empty(), "the create was refused");
    let create = &commands[0];
    assert_eq!(create.env["PATH"], "/engine/bin");
    assert!(
        create.args.iter().all(|arg| !arg.starts_with("PATH")),
        "{:?}",
        create.args
    );
}

/// The start command carries the engine's environment and none of the child's secret values.
#[test]
fn the_start_carries_the_engines_environment_and_none_of_the_childs_values() {
    let inner = Arc::new(Recording::default());
    let _ = launcher(&inner).start_child(&child(Some("/w/p")));
    let start = inner.0.lock().unwrap()[1].clone();
    assert!(!start.env.contains_key("SECRET"));
    assert_eq!(start.env["XDG_RUNTIME_DIR"], "/run/user/1000");
}

/// Hosts that say what they were asked for, and refuse.
#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<(String, String)>>);

impl ContainerHosts for Arc<Asked> {
    fn host_for(&self, engine: &str, project: &str) -> Result<ContainerHost, String> {
        self.0
            .lock()
            .unwrap()
            .push((engine.to_string(), project.to_string()));
        Err(errmsg::NO_ENGINE.to_string())
    }
}

/// The container host is chosen by the child's engine and the directory it works in, from which the project's own image follows.
#[test]
fn a_childs_host_is_asked_for_its_engine_and_its_project() {
    let asked = Arc::new(Asked::default());
    let launcher = ContainerLauncher::new(
        Arc::new(Recording::default()),
        MountSelection::new(
            Path::new(HOME),
            SensitiveNames {
                store_file: "ctxloom.db",
                keys_dir: "keys",
            },
            Arc::new(FakeTree::new()),
        ),
        Arc::clone(&asked),
        Path::new(HOME),
    );
    let _ = launcher.start_child(&child(Some("/w/p")));
    assert_eq!(
        *asked.0.lock().unwrap(),
        [("opencode".to_string(), "/w/p".to_string())]
    );
}

const SECRET: &str = "/s/claude-token";
const SECRET_VALUE: &str = "fake-secret-value-for-test"; // gitleaks:allow

fn with_secret_file() -> Launch {
    let mut launch = child(Some("/w/p"));
    launch.env.insert(
        "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
        SECRET_VALUE.to_string(),
    );
    launch.secret_files = vec![run_ports::SecretFile {
        variable: "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
        path: SECRET.to_string(),
    }];
    launch
}

/// A `${file:}` secret is bound read-only at /run/secrets/NAME, and neither its value nor its name travels in the create's argv or the engine CLI's environment.
#[test]
fn a_file_source_is_mounted_read_only_at_run_secrets_and_its_value_is_never_given() {
    let inner = Arc::new(Recording::default());
    launcher(&inner).start_child(&with_secret_file()).ok();
    let create = inner.0.lock().unwrap()[0].clone();
    assert!(
        create.args.contains(&format!(
            "type=bind,src={SECRET},dst=/run/secrets/CLAUDE_CODE_OAUTH_TOKEN,ro"
        )),
        "{:?}",
        create.args
    );
    assert!(
        create.args.iter().all(|a| !a.contains(SECRET_VALUE)),
        "the value is in the argv"
    );
    assert!(
        create.env.values().all(|v| !v.contains(SECRET_VALUE)),
        "the value is in the engine CLI's environment"
    );
    assert!(!create.env.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(
        !create
            .args
            .windows(2)
            .any(|w| w == ["-e", "CLAUDE_CODE_OAUTH_TOKEN"]),
        "the variable is not given by name: the container reads the mount"
    );
}

/// With a secret file the engine is started through a shell that reads the mounted file into the variable before running the program.
#[test]
fn a_contained_engine_with_a_secret_file_is_started_through_a_shell_that_reads_it() {
    let inner = Arc::new(Recording::default());
    launcher(&inner).start_child(&with_secret_file()).ok();
    let args = inner.0.lock().unwrap()[0].args.clone();
    let at = args
        .iter()
        .position(|a| a == "localhost/engine:1")
        .expect("the image");
    assert_eq!(&args[at + 1..at + 3], ["sh", "-c"]);
    assert!(args[at + 3].contains("/run/secrets/"), "{}", args[at + 3]);
    assert_eq!(
        &args[at + 4..],
        [
            "ctxloom-secrets",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "--",
            "opencode",
            "acp"
        ]
    );
}

/// A child with no secret file starts as its own program with no shell wrapper and no secrets mount.
#[test]
fn a_child_with_no_secret_file_is_started_as_its_program_and_names_no_secret_mount() {
    let inner = Arc::new(Recording::default());
    launcher(&inner).start_child(&child(Some("/w/p"))).ok();
    let args = inner.0.lock().unwrap()[0].args.clone();
    assert!(args.iter().all(|a| !a.contains("/run/secrets")), "{args:?}");
    assert!(!args.contains(&"sh".to_string()));
}

const SESSION_HOME: &str = "/h/.ctxloom/projects/calm-otter/sessions/kid/home";

fn with_session_home(home: &str) -> Launch {
    let mut launch = child(Some("/w/p"));
    launch.session_home = home.to_string();
    launch
}

/// The home ctxloom prepared for a contained child is mounted read-write into its container where the host has it.
#[test]
fn a_childs_prepared_home_is_mounted_in_its_container() {
    let inner = Arc::new(Recording::default());
    launcher(&inner)
        .start_child(&with_session_home(SESSION_HOME))
        .ok();
    let create = inner.0.lock().unwrap()[0].args.clone();
    let at = create
        .iter()
        .position(|arg| {
            arg.contains(&format!("src={SESSION_HOME}"))
                || arg.starts_with(&format!("{SESSION_HOME}:"))
        })
        .unwrap_or_else(|| panic!("the home is not mounted: {create:?}"));
    assert!(create[at].contains(SESSION_HOME), "{}", create[at]);
}

/// A container's HOME is the mounted session home, not the user's host home, which does not exist in the container.
#[test]
fn a_childs_container_home_is_the_mounted_session_home_not_the_hosts() {
    let inner = Arc::new(Recording::default());
    let mut launch = with_session_home(SESSION_HOME);
    launch
        .env
        .insert("HOME".to_string(), "/home/alice".to_string());
    launcher(&inner).start_child(&launch).ok();
    let create = inner.0.lock().unwrap()[0].args.clone();
    let homes: Vec<&String> = create.iter().filter(|a| a.starts_with("HOME=")).collect();
    assert_eq!(homes, vec![&format!("HOME={SESSION_HOME}")], "{create:?}");
}

/// A session home outside the ctxloom home, such as the user's real home under `session_home: host`, is never mounted and the launch is refused.
#[test]
fn a_home_outside_the_ctxloom_home_is_refused_and_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let refused = launcher(&inner)
        .start_child(&with_session_home("/home/user"))
        .unwrap_err();
    assert_eq!(refused.detail, errmsg::SESSION_HOME_OUTSIDE_HOME);
    assert!(inner.0.lock().unwrap().is_empty());
}

/// A child with no prepared home mounts none.
#[test]
fn a_child_with_no_prepared_home_mounts_none() {
    let inner = Arc::new(Recording::default());
    launcher(&inner).start_child(&child(Some("/w/p"))).ok();
    let create = inner.0.lock().unwrap()[0].args.clone();
    assert!(
        create.iter().all(|arg| !arg.contains("/projects/")),
        "{create:?}"
    );
}

const GUEST: &str = "/g/ctxloom-guest";

/// A launcher given the guest binary `bytes` at [`GUEST`], on a real file the
/// preflight reads and in the tree the mount plan walks.
fn guest_launcher(inner: &Arc<Recording>, bytes: Option<&[u8]>) -> ContainerLauncher {
    let fs = Arc::new(file_system::Rooted::temp().expect("a root"));
    if let Some(bytes) = bytes {
        fs.create_dir_all(Path::new("/g"), os::Mode::DIR)
            .expect("dir");
        fs.write_atomic(
            Path::new(GUEST),
            bytes,
            file_system::Perms::Exact(os::Mode::from_bits(0o644)),
        )
        .expect("the guest");
    }
    launcher_with_tree(inner.clone(), |tree| tree.dir("/g").file(GUEST, "x"))
        .with_guest(fs, Path::new(GUEST))
}

fn with_endpoint(endpoint: &str) -> Launch {
    let mut launch = child(Some("/w/p"));
    launch.env.insert(
        run_ports::ENDPOINT_VARIABLE.to_string(),
        endpoint.to_string(),
    );
    launch
}

/// The installed static ctxloom is bound read-only at /usr/local/bin/ctxloom, where the image's PATH finds it.
#[test]
fn the_installed_static_ctxloom_is_mounted_read_only_where_the_images_path_finds_it() {
    let inner = Arc::new(Recording::default());
    guest_launcher(&inner, Some(&crate::container_guest::static_elf()))
        .start_child(&child(Some("/w/p")))
        .ok();
    let create = inner.0.lock().unwrap()[0].clone();
    assert!(
        create.args.contains(&format!(
            "type=bind,src={GUEST},dst=/usr/local/bin/ctxloom,ro"
        )),
        "{:?}",
        create.args
    );
}

/// A missing or unrunnable guest binary refuses the launch deterministically, naming the path and the guest-unusable code, before any container is created.
#[test]
fn a_child_with_no_runnable_guest_is_refused_at_the_launch_and_nothing_is_created() {
    let inner = Arc::new(Recording::default());
    for bytes in [None, Some(b"#!/bin/sh\n".as_slice())] {
        let refused = guest_launcher(&inner, bytes)
            .start_child(&child(Some("/w/p")))
            .unwrap_err();
        assert!(refused.deterministic);
        assert!(refused.detail.contains(GUEST), "{}", refused.detail);
        assert!(
            refused
                .detail
                .contains("ctxloom-compose-container-guest-unusable"),
            "{}",
            refused.detail
        );
    }
    assert!(
        inner.0.lock().unwrap().is_empty(),
        "a container was created"
    );
}

/// A child whose daemon endpoint is the host's loopback cannot reach the daemon from a container, so the launch is refused before creating one.
#[test]
fn a_child_whose_daemon_endpoint_is_the_hosts_loopback_is_refused_at_the_launch() {
    let inner = Arc::new(Recording::default());
    let guest = crate::container_guest::static_elf();
    let refused = guest_launcher(&inner, Some(&guest))
        .start_child(&with_endpoint("https://127.0.0.1:38831"))
        .unwrap_err();
    assert!(refused.deterministic);
    assert!(
        refused
            .detail
            .contains("ctxloom-compose-container-daemon-unreachable")
            && refused.detail.contains("https://127.0.0.1:38831"),
        "{}",
        refused.detail
    );
    assert!(
        inner.0.lock().unwrap().is_empty(),
        "a container was created"
    );
}

/// A unix-socket daemon endpoint passes the reachability check and the container is created.
#[test]
fn a_child_whose_daemon_endpoint_is_a_socket_passes_the_reach_check() {
    let inner = Arc::new(Recording::default());
    let guest = crate::container_guest::static_elf();
    guest_launcher(&inner, Some(&guest))
        .start_child(&with_endpoint("unix:///run/ctxloom/s"))
        .ok();
    assert!(!inner.0.lock().unwrap().is_empty(), "it was created");
}

/// Without a guest the launcher mounts no ctxloom but still refuses a loopback daemon endpoint.
#[test]
fn a_launcher_given_no_guest_mounts_no_ctxloom_and_still_refuses_an_unreachable_daemon() {
    let inner = Arc::new(Recording::default());
    let refused = launcher(&inner).start_child(&with_endpoint("https://127.0.0.1:38831"));
    assert!(refused.unwrap_err().detail.contains("daemon-unreachable"));
    assert!(inner.0.lock().unwrap().is_empty());
    let started = launcher(&inner).start_child(&child(Some("/w/p")));
    assert_eq!(started.unwrap_err().detail, "recorded");
    let create = inner.0.lock().unwrap()[0].clone();
    assert!(create
        .args
        .iter()
        .all(|a| !a.contains("/usr/local/bin/ctxloom")));
}

fn network_of(inner: &Arc<Recording>) -> String {
    let create = inner.0.lock().unwrap()[0].args.clone();
    let at = create
        .iter()
        .position(|a| a == "--network")
        .expect("--network");
    create[at + 1].clone()
}

/// A child with no host ports gets the pasta network with no forwards.
#[test]
fn a_child_with_no_host_ports_states_pasta_and_forwards_nothing() {
    let inner = Arc::new(Recording::default());
    let _ = launcher(&inner).start_child(&child(Some("/w/p")));
    assert_eq!(network_of(&inner), "pasta");
}

/// Each host port a child asks for is forwarded as one pasta TCP forward.
#[test]
fn a_childs_host_ports_are_forwarded_one_pasta_forward_each() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch.host_ports = vec![11434, 8080];
    let _ = launcher(&inner).start_child(&launch);
    assert_eq!(network_of(&inner), "pasta:-T,11434,-T,8080");
}

/// A forwarded host port that is the daemon's own would expose it to the child, so the launch is refused.
#[test]
fn a_host_port_that_is_the_daemons_own_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch.host_ports = vec![11434, 42657];
    let refused = launcher(&inner)
        .with_daemon_ports(vec![42657])
        .start_child(&launch)
        .unwrap_err();
    assert!(
        refused.detail.contains("host-port-is-the-daemons"),
        "{}",
        refused.detail
    );
    assert!(inner.0.lock().unwrap().is_empty());
}
