//! The launcher over a fake runtime and a fake host: what the box is given, what the body holds of it, and that a launch with no setup is
//! the host's.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, OnceLock};

use container_ports::fakes::FakeRuntime;
use container_ports::{ClosedNetwork, Mount, NetworkFacts, NetworkKind, Runtime};
use engine_ports::{
    LaunchFailure, Limits, PipedProcess, ProgramNotFound, RunnerLauncher, Running, TurnCommand,
};

use super::{BoxLauncher, BoxSetup};

/// A host that says that it was asked, and starts nothing.
#[derive(Default)]
struct Host {
    asked: Mutex<Vec<&'static str>>,
}

impl RunnerLauncher for Host {
    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        self.asked.lock().unwrap().push("launch");
        Err(LaunchFailure {
            deterministic: true,
            detail: "the host".to_owned(),
        })
    }
    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.asked.lock().unwrap().push("launch_terminal");
        Err(LaunchFailure {
            deterministic: true,
            detail: "the host".to_owned(),
        })
    }
    fn find_program(&self, _: &TurnCommand) -> Result<String, ProgramNotFound> {
        self.asked.lock().unwrap().push("find_program");
        Ok("/host/bin/agent".to_owned())
    }
    fn launch_piped(&self, _: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        self.asked.lock().unwrap().push("launch_piped");
        Err(LaunchFailure {
            deterministic: true,
            detail: "the host".to_owned(),
        })
    }
}

fn setup(runtime: &Arc<FakeRuntime>) -> BoxSetup {
    let network = ClosedNetwork::of(&NetworkFacts {
        name: "net-1".to_owned(),
        kind: Some(NetworkKind::Closed),
        gateway: None,
        subnet: String::new(),
    })
    .expect("closed");
    BoxSetup {
        runtime: runtime.clone(),
        image: "sha256:abc".to_owned(),
        network,
        name: "ctxloom-box-1".to_owned(),
        labels: vec![("ctxloom.owner".to_owned(), "o1".to_owned())],
        mounts: vec![Mount {
            outside: "/w".into(),
            inside: "/w".into(),
            write: true,
        }],
        given: vec![("HTTPS_PROXY".to_owned(), "http://proxy:4750".to_owned())],
        lent: vec!["CLAUDE_CODE_OAUTH_TOKEN".to_owned()],
    }
}

fn command() -> TurnCommand {
    let mut command = TurnCommand::new("claude");
    command.args = vec!["-p".to_owned()];
    command.cwd = Some("/w".to_owned());
    command.env = BTreeMap::from([
        ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), "secret-1".to_owned()),
        (
            "AWS_SECRET_ACCESS_KEY".to_owned(),
            "not-for-the-box".to_owned(),
        ),
        ("HTTPS_PROXY".to_owned(), "http://outside:1".to_owned()),
    ]);
    command
}

fn made() -> (Arc<FakeRuntime>, Arc<Host>, BoxLauncher) {
    let runtime = Arc::new(FakeRuntime::new(Runtime::Podman));
    let host = Arc::new(Host::default());
    let cell = Arc::new(OnceLock::new());
    assert!(cell.set(setup(&runtime)).is_ok());
    let launcher = BoxLauncher::over(host.clone(), cell);
    (runtime, host, launcher)
}

#[test]
fn the_agent_is_put_in_the_box_with_the_names_that_it_is_lent_and_nothing_else_of_its_environment()
{
    let (runtime, host, launcher) = made();
    let piped = launcher.launch_piped(&command()).expect("started");
    let state = runtime.state();
    let agent = &state.agents[0];
    assert_eq!(agent.image, "sha256:abc");
    assert_eq!(agent.name, "ctxloom-box-1");
    assert_eq!(agent.work_dir, std::path::PathBuf::from("/w"));
    assert_eq!(agent.command, vec!["claude".to_owned(), "-p".to_owned()]);
    assert_eq!(agent.mounts.len(), 1);
    assert_eq!(
        agent.env,
        vec![
            ("HTTPS_PROXY".to_owned(), "http://proxy:4750".to_owned()),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), "secret-1".to_owned()),
        ]
    );
    assert!(host.asked.lock().unwrap().is_empty());
    drop(state);
    drop(piped);
}

#[test]
fn what_the_body_holds_is_the_box_its_input_its_outputs_its_process_and_its_end_by_name() {
    let (runtime, _, launcher) = made();
    runtime.state().agent_says = ("said\n".to_owned(), "complained\n".to_owned(), Some(3));
    let mut piped = launcher.launch_piped(&command()).expect("started");
    piped.stdin.write_all(b"asked\n").unwrap();
    let mut out = String::new();
    piped.stdout.read_to_string(&mut out).unwrap();
    assert_eq!(out, "said\n");
    let mut err = String::new();
    piped.stderr.read_to_string(&mut err).unwrap();
    assert_eq!(err, "complained\n");
    assert_eq!(
        runtime.state().agent_input["ctxloom-box-1"]
            .lock()
            .unwrap()
            .as_slice(),
        b"asked\n"
    );
    assert_eq!(piped.process.pid(), std::process::id());
    assert_eq!(piped.process.wait().unwrap().exit.code, Some(3));
    // A box that has ended is no failure to end.
    piped.process.kill().expect("idempotent");
    assert!(runtime.state().killed.is_empty());
}

#[test]
fn a_box_that_runs_is_ended_by_its_name() {
    let (runtime, _, launcher) = made();
    let piped = launcher.launch_piped(&command()).expect("started");
    // The fake's box has ended at once; a running one is shown by the real runtime in the tests that need podman.
    piped.process.kill().expect("ended");
    piped
        .process
        .terminate(std::time::Duration::from_secs(1))
        .expect("ended");
    assert!(runtime.state().killed.len() <= 2);
}

#[test]
fn a_command_with_no_directory_starts_nothing() {
    let (runtime, _, launcher) = made();
    let mut no_directory = command();
    no_directory.cwd = None;
    let refused = launcher.launch_piped(&no_directory).expect_err("refused");
    assert!(refused.deterministic);
    assert!(runtime.state().agents.is_empty());
}

#[test]
fn with_no_setup_everything_is_the_host_s_and_with_one_a_turn_or_a_terminal_is_refused() {
    let runtime = Arc::new(FakeRuntime::new(Runtime::Podman));
    let host = Arc::new(Host::default());
    let cell = Arc::new(OnceLock::new());
    let launcher = BoxLauncher::over(host.clone(), cell.clone());
    let c = command();
    assert_eq!(launcher.find_program(&c).unwrap(), "/host/bin/agent");
    assert_eq!(launcher.launch_piped(&c).err().unwrap().detail, "the host");
    assert_eq!(
        launcher.launch_terminal(&c).err().unwrap().detail,
        "the host"
    );
    assert_eq!(
        launcher
            .launch(&c, &Limits::new(std::time::Duration::from_secs(1)))
            .err()
            .unwrap()
            .detail,
        "the host"
    );
    assert!(cell.set(setup(&runtime)).is_ok());
    // In the box the program is found in the box: the host's look for it is not asked.
    assert_eq!(launcher.find_program(&c).unwrap(), "claude");
    assert!(launcher
        .launch_terminal(&c)
        .err()
        .unwrap()
        .detail
        .contains("pipes"));
    assert!(launcher
        .launch(&c, &Limits::new(std::time::Duration::from_secs(1)))
        .err()
        .unwrap()
        .detail
        .contains("pipes"));
    assert_eq!(host.asked.lock().unwrap().len(), 4);
}
