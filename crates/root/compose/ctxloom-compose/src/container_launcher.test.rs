//! A child's launch becomes a validated container: the engine is asked to
//! create it from the spec's argv, then to start it attached, and a launch
//! that is no child's, or has no directory to work in, starts nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use container_runtime::{Cli, Ids, Ownership};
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
    let mut tree = FakeTree::new().dir("/w/p/.git/hooks").dir("/w/p/.ctxloom");
    for pattern in PRIVATE_STATE_PATTERNS {
        tree = match pattern.strip_prefix('/') {
            Some("project-id") => tree.file("/w/p/.ctxloom/project-id", "calm-otter"),
            Some(name) => tree.dir(&format!("/w/p/.ctxloom/{name}")),
            None => tree.file("/w/p/.ctxloom/x.lock", ""),
        };
    }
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
            env: BTreeMap::from([("XDG_RUNTIME_DIR".to_string(), "/run/user/1000".to_string())]),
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

#[test]
fn flags_a_test_adds_come_after_the_verb_and_after_validation() {
    let inner = Arc::new(Recording::default());
    let _ = launcher(&inner)
        .with_unvalidated_flags(vec!["--network=host".to_string()])
        .start_child(&child(Some("/w/p")));
    let create = inner.0.lock().unwrap()[0].args.clone();
    assert_eq!(create[..2], ["create", "--network=host"]);
}

struct NoEngine;

impl ContainerHosts for NoEngine {
    fn host_for(&self, _engine: &str) -> Result<ContainerHost, String> {
        Err(errmsg::NO_ENGINE.to_string())
    }
}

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

#[test]
fn a_child_with_no_directory_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let refused = launcher(&inner).start_child(&child(None)).unwrap_err();
    assert_eq!(refused.detail, errmsg::NO_PROJECT);
    assert!(inner.0.lock().unwrap().is_empty());
}

#[test]
fn a_launch_that_is_no_childs_starts_nothing() {
    let inner = Arc::new(Recording::default());
    let mut launch = child(Some("/w/p"));
    launch.kind = LaunchKind::OneShot;
    let refused = launcher(&inner).start_child(&launch).unwrap_err();
    assert_eq!(refused.detail, errmsg::NOT_A_CHILD);
    assert!(inner.0.lock().unwrap().is_empty());
}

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

#[test]
fn the_start_carries_the_engines_environment_and_none_of_the_childs_values() {
    let inner = Arc::new(Recording::default());
    let _ = launcher(&inner).start_child(&child(Some("/w/p")));
    let start = inner.0.lock().unwrap()[1].clone();
    assert!(!start.env.contains_key("SECRET"));
    assert_eq!(start.env["XDG_RUNTIME_DIR"], "/run/user/1000");
}
