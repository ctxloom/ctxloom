//! The launcher over a fake runtime and a fake host: what the box is given, what the body holds of it, and that a launch with no setup is
//! the host's.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use container_ports::fakes::FakeRuntime;
use container_ports::{AgentBox, ClosedNetwork, Mount, NetworkFacts, NetworkKind, Runtime};
use engine_ports::{
    LaunchFailure, Limits, PipedProcess, ProgramNotFound, RunnerLauncher, Running, TurnCommand,
};

use super::{BoxLauncher, BoxStart, SharedSetup, Started};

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

/// What a start makes: the box that the test describes, and a count of how often what was made for it was taken away.
struct Start {
    runtime: Arc<FakeRuntime>,
    after: Arc<AtomicUsize>,
    fails: bool,
}

impl BoxStart for Start {
    fn program(&self, command: &TurnCommand) -> String {
        format!("in-the-box/{}", command.program)
    }

    fn start(&self, command: &TurnCommand) -> Result<Started, String> {
        if self.fails {
            return Err("the way out could not be made".to_owned());
        }
        let network = ClosedNetwork::of(&NetworkFacts {
            name: "net-1".to_owned(),
            kind: Some(NetworkKind::Closed),
            gateway: None,
            subnet: String::new(),
        })
        .expect("closed");
        let mut words = vec![command.program.clone()];
        words.extend(command.args.iter().cloned());
        let after = Arc::clone(&self.after);
        Ok(Started {
            agent: AgentBox {
                name: "ctxloom-box-1".to_owned(),
                image: "sha256:abc".to_owned(),
                network,
                labels: vec![("ctxloom.owner".to_owned(), "o1".to_owned())],
                mounts: vec![Mount {
                    outside: "/w".into(),
                    inside: "/w".into(),
                    write: true,
                }],
                env: vec![("HTTPS_PROXY".to_owned(), "http://proxy:4750".to_owned())],
                work_dir: "/w".into(),
                command: words,
                memory_mb: 1024,
            },
            runtime: self.runtime.clone(),
            after: Box::new(move || {
                after.fetch_add(1, Ordering::SeqCst);
            }),
            launched: Box::new(|| false),
        })
    }

    fn end(&self) -> Vec<String> {
        Vec::new()
    }
}

fn command() -> TurnCommand {
    let mut command = TurnCommand::new("claude");
    command.args = vec!["-p".to_owned()];
    command.cwd = Some("/w".to_owned());
    command.env = BTreeMap::new();
    command
}

fn made() -> (Arc<FakeRuntime>, Arc<Host>, BoxLauncher, Arc<AtomicUsize>) {
    let runtime = Arc::new(FakeRuntime::new(Runtime::Podman));
    let host = Arc::new(Host::default());
    let after = Arc::new(AtomicUsize::new(0));
    let cell: SharedSetup = Arc::new(OnceLock::new());
    let start: Arc<dyn BoxStart> = Arc::new(Start {
        runtime: runtime.clone(),
        after: after.clone(),
        fails: false,
    });
    assert!(cell.set(start).is_ok());
    let launcher = BoxLauncher::over(host.clone(), cell);
    (runtime, host, launcher, after)
}

#[test]
fn the_agent_is_put_in_the_box_that_the_start_made_and_the_host_is_not_asked() {
    let (runtime, host, launcher, _) = made();
    let piped = launcher.launch_piped(&command()).expect("started");
    let state = runtime.state();
    let agent = &state.agents[0];
    assert_eq!(agent.image, "sha256:abc");
    assert_eq!(agent.name, "ctxloom-box-1");
    assert_eq!(agent.work_dir, std::path::PathBuf::from("/w"));
    assert_eq!(agent.command, vec!["claude".to_owned(), "-p".to_owned()]);
    assert!(host.asked.lock().unwrap().is_empty());
    drop(state);
    drop(piped);
}

#[test]
fn what_the_body_holds_is_the_box_its_input_its_outputs_its_process_and_its_end() {
    let (runtime, _, launcher, after) = made();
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
    assert_eq!(
        after.load(Ordering::SeqCst),
        0,
        "not before the box has ended"
    );
    assert_eq!(piped.process.wait().unwrap().exit.code, Some(3));
    // What was made for the box goes when it has ended, once, however often its end is asked.
    assert_eq!(piped.process.wait().unwrap().exit.code, Some(3));
    assert!(piped.process.try_wait().unwrap().is_some());
    assert_eq!(after.load(Ordering::SeqCst), 1);
    // A box that has ended is no failure to end.
    piped.process.kill().expect("idempotent");
    assert!(runtime.state().killed.is_empty());
}

#[test]
fn a_start_that_cannot_make_the_box_is_a_start_that_did_not_happen_with_its_words() {
    let runtime = Arc::new(FakeRuntime::new(Runtime::Podman));
    let cell: SharedSetup = Arc::new(OnceLock::new());
    let start: Arc<dyn BoxStart> = Arc::new(Start {
        runtime: runtime.clone(),
        after: Arc::new(AtomicUsize::new(0)),
        fails: true,
    });
    assert!(cell.set(start).is_ok());
    let launcher = BoxLauncher::over(Arc::new(Host::default()), cell);
    let refused = launcher.launch_piped(&command()).expect_err("refused");
    assert!(refused.deterministic);
    assert!(refused.detail.contains("the way out could not be made"));
    assert!(runtime.state().agents.is_empty());
}

#[test]
fn a_start_of_the_box_that_failed_and_left_it_running_has_it_ended_before_what_was_made_for_it_is_taken_away(
) {
    use container_ports::ContainerRuntime as _;
    let (runtime, _, launcher, after) = made();
    runtime.state().refuse_start = Some("timed out".to_owned());
    let refused = launcher.launch_piped(&command()).expect_err("refused");
    assert!(refused.deterministic);
    assert!(runtime.state().killed.contains(&"ctxloom-box-1".to_owned()));
    assert_eq!(runtime.is_running("ctxloom-box-1"), Ok(false));
    assert_eq!(after.load(Ordering::SeqCst), 1);
}

#[test]
fn with_no_start_everything_is_the_host_s_and_with_one_a_turn_or_a_terminal_is_refused() {
    let runtime = Arc::new(FakeRuntime::new(Runtime::Podman));
    let host = Arc::new(Host::default());
    let cell: SharedSetup = Arc::new(OnceLock::new());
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
    let start: Arc<dyn BoxStart> = Arc::new(Start {
        runtime,
        after: Arc::new(AtomicUsize::new(0)),
        fails: false,
    });
    assert!(cell.set(start).is_ok());
    // In the box the program is the box's: the host's look for it is not asked.
    assert_eq!(launcher.find_program(&c).unwrap(), "in-the-box/claude");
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

/// An ending over the host's: for an agent in a box the place that is told is the container by its name; for one on the host it is
/// what the host said.
#[test]
fn an_agent_in_a_box_is_told_by_its_containers_name_and_one_on_the_host_as_the_host_says() {
    use worker_ports::{CannotEnd, CannotIdentify, Ended, Ending, Process};
    struct Host;
    impl Ending for Host {
        fn identify(&self, pid: u32) -> Result<Process, CannotIdentify> {
            Ok(Process {
                pid,
                started: "t".to_owned(),
                place: String::new(),
            })
        }
        fn end(&self, _: &Process, _: std::time::Duration) -> Result<Ended, CannotEnd> {
            Ok(Ended::Gone)
        }
    }
    struct Named;
    impl BoxStart for Named {
        fn program(&self, command: &TurnCommand) -> String {
            command.program.clone()
        }
        fn start(&self, _: &TurnCommand) -> Result<Started, String> {
            Err("not here".to_owned())
        }
        fn end(&self) -> Vec<String> {
            Vec::new()
        }
        fn box_name(&self) -> Option<String> {
            Some("ctxloom-next-o1-agent".to_owned())
        }
    }
    let setup: SharedSetup = Arc::new(OnceLock::new());
    let ending = super::BoxEnding::over(Arc::new(Host), Arc::clone(&setup));
    let on_host = ending.identify(5).unwrap();
    assert_eq!(on_host.container(), None);
    assert_eq!((on_host.pid, on_host.started.as_str()), (5, "t"));
    let _ = setup.set(Arc::new(Named));
    let boxed = ending.identify(5).unwrap();
    assert_eq!(boxed.container(), Some("ctxloom-next-o1-agent"));
}

/// A program of the box that the runtime ended for want of memory: the box's end says "memory" and the limit's name, so that the person
/// knows what to change; a box that ended in another way says nothing.
#[test]
fn an_agent_whose_box_ran_out_of_memory_has_an_end_that_says_memory() {
    // (the runtime's word, how the agent's box ended, what the end says): a program that was ended while the agent went on and ended well
    // is not the agent's end.
    for (oom, code, says) in [(true, 137, true), (false, 137, false), (true, 0, false)] {
        let (runtime, _host, launcher, _) = made();
        runtime.state().agent_out_of_memory = oom;
        runtime.state().agent_says = (String::new(), String::new(), Some(code));
        let piped = launcher.launch_piped(&command()).expect("started");
        let waited = piped.process.wait().expect("ended");
        assert_eq!(waited.detail.contains("memory"), says, "{waited:?}");
        assert_eq!(waited.exit.code, Some(code));
    }
}
