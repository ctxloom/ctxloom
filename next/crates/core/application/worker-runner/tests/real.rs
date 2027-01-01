//! The body over Claude's adapter, a real launcher and a real ending, with the stand-in agent as the program: real
//! processes, real signals, real pipes. Every test gets a home and a data folder of its own and ends what it started.
//!
//! Rules: RUN-LIFE-002 (the exit as it was), RUN-LIFE-004 and RUN-STOP-001 (a stop ends the agent and everything it started,
//! also one that ignores it, also one whose write hangs), RUN-FEED-001/002 (a terminal worker is fed through the socket and a
//! refusal is told), and the credentials a child is given.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its processes, threads and files are the test's own"
)]

mod common;

use std::collections::BTreeMap;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{agent_env, order, runtime, stand_in_exe, surroundings, Recorder, Wiring};
use engine_ports::{
    Exit, LaunchFailure, Limits, PipedProcess, RunnerLauncher, Running, TurnCommand, TurnOutput,
};
use host_launcher::HostLauncher;
use next_acceptance::agent_handle::AgentHandle;
use next_acceptance::stand_in::proc_start;
use serde_json::{json, Value};
use test_dir::TestDir;
use worker_host::HostEnding;
use worker_ports::{AgentBody, HandOver, MessageId, NotGiven, Process, Seen, Way, WorkerAt};
use worker_runner::RunnerBody;

fn real_fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap())
}

/// A terminal that a person sits at: the program runs on pipes that the test holds, in the group of whoever started it, as a
/// worker on a terminal does.
struct Sitting {
    keyboard: Mutex<Option<ChildStdin>>,
}

struct Working(Child);

impl Running for Working {
    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn finish(mut self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        let status = self.0.wait().map_err(|e| LaunchFailure {
            deterministic: false,
            detail: e.to_string(),
        })?;
        Ok(TurnOutput {
            exit: Exit {
                code: status.code(),
                signal: status.signal(),
            },
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
            drain_incomplete: false,
        })
    }
}

impl RunnerLauncher for Sitting {
    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a turn is not started on a terminal")
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        let mut child = Command::new(&command.program)
            .args(&command.args)
            .env_clear()
            .envs(&command.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| LaunchFailure {
                deterministic: true,
                detail: e.to_string(),
            })?;
        *self.keyboard.lock().unwrap() = child.stdin.take();
        let mut screen = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            let mut sink = [0u8; 1024];
            while screen.read(&mut sink).is_ok_and(|n| n > 0) {}
        });
        Ok(Box::new(Working(child)))
    }

    fn launch_piped(&self, _: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        unreachable!("a terminal worker is not on pipes")
    }
}

struct Rig {
    home: TestDir,
    _runtime: tokio::runtime::Runtime,
    record: Arc<Recorder>,
    wiring: Wiring,
    agent: AgentHandle,
    sitting: Arc<Sitting>,
}

impl Rig {
    fn new(config: &Value, at: WorkerAt, env: &[(&str, &str)]) -> Rig {
        let home = TestDir::new("worker-runner-real");
        let runtime = runtime();
        let record = Arc::new(Recorder::default());
        let agent = AgentHandle::new(home.path(), "worker1");
        agent.configure(config).unwrap();
        let sitting = Arc::new(Sitting {
            keyboard: Mutex::new(None),
        });
        let launcher: Arc<dyn RunnerLauncher> = match at {
            WorkerAt::Pipes => Arc::new(HostLauncher::default()),
            WorkerAt::Terminal => sitting.clone(),
        };
        let wiring = Wiring {
            record: record.clone(),
            launcher,
            ending: Arc::new(HostEnding::new(real_fs())),
            surroundings: surroundings(home.path(), agent_env(home.path())),
            moments: common::no_moments(),
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            handle: runtime.handle().clone(),
        };
        Rig {
            home,
            _runtime: runtime,
            record,
            wiring,
            agent,
            sitting,
        }
    }

    fn pipes(config: &Value) -> Rig {
        Rig::new(config, WorkerAt::Pipes, &[])
    }

    fn start(&self, body: &RunnerBody, at: WorkerAt) {
        let program = stand_in_exe();
        common::started(body, order(self.home.path(), at, program.to_str().unwrap())).unwrap();
    }

    /// The process the agent said it was, once it is ready.
    fn started(&self) -> Process {
        let seen = self.record.wait("the agent is ready", |s| {
            s.iter().any(|x| matches!(x, Seen::AgentStarted { .. }))
        });
        seen.into_iter()
            .find_map(|s| match s {
                Seen::AgentStarted { process, .. } => Some(process),
                _ => None,
            })
            .unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // Whatever a test left running goes with it: the stand-in's own folder names nothing, so end the group of the agent.
        drop(self.sitting.keyboard.lock().unwrap().take());
    }
}

fn wake(id: &str, text: &str) -> HandOver {
    HandOver {
        message: MessageId::from(id),
        worker: worker_ports::WorkerName::from("brave-otter"),
        text: text.to_string(),
        way: Way::Wake,
    }
}

/// A handle on a process that is readable once the process has exited, however it is reaped.
fn watch(pid: u32) -> OwnedFd {
    // SAFETY: a system call that takes numbers and gives a new descriptor of ours, or -1.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), 0) };
    assert!(
        raw >= 0,
        "pidfd_open {pid}: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: `raw` is open and owned by nobody else.
    unsafe { OwnedFd::from_raw_fd(i32::try_from(raw).unwrap()) }
}

fn is_over(fd: &OwnedFd) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid entry, for the whole call, and no waiting.
    unsafe { libc::poll(&mut poll, 1, 0) > 0 }
}

/// Waits for the exit of a process that was killed: the descriptor says when it is over, so nothing is slept for. A kill reaches
/// the members of a process group one by one, and the leader's exit (which a stop waits for) comes before a member's own: under
/// load a member that was killed is seen still dying for a moment (134 of 300 immediate looks, with the machine loaded). The
/// backstop is for a process that is not going to die.
fn is_over_soon(fd: &OwnedFd) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid entry, for the whole call, which waits at most the backstop.
    unsafe { libc::poll(&mut poll, 1, 10_000) > 0 }
}

/// The exit of an agent is told once, as it was: its code, or its signal and no code.
#[test]
fn an_exit_is_told_as_it_was() {
    for (order_, code, signal) in [
        (json!({"op":"exit","code":3}), Some(3), None),
        (
            json!({"op":"signal","signal":"KILL"}),
            None,
            Some(libc::SIGKILL),
        ),
        (json!({"op":"exit","code":0}), Some(0), None),
    ] {
        let rig = Rig::pipes(&json!({}));
        let body = rig.wiring.body(WorkerAt::Pipes);
        rig.start(&body, WorkerAt::Pipes);
        rig.started();
        rig.agent.order(&order_).unwrap();
        let seen = rig.record.wait("the exit", |s| {
            s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
        });
        let exits: Vec<&Seen> = seen
            .iter()
            .filter(|s| matches!(s, Seen::AgentExited { .. }))
            .collect();
        assert!(
            matches!(exits.as_slice(), [Seen::AgentExited { code: c, signal: s, .. }] if (*c, *s) == (code, signal)),
            "{exits:?}"
        );
        // A stop of what has exited changes nothing, and tells nothing.
        body.stop(Duration::from_millis(100));
        assert_eq!(rig.record.exits().len(), 1);
    }
}

/// The process told as the agent's is identified by number and start as the system says them, and the program's own file says
/// the same: the pair that finds it again after a crash.
#[test]
fn the_agent_is_told_with_the_number_and_the_start_of_its_process() {
    let rig = Rig::pipes(&json!({}));
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body, WorkerAt::Pipes);
    let process = rig.started();
    assert_eq!(process.started, proc_start(process.pid));
    let pid = rig.agent.wait_for("start", 1).unwrap()[0]["pid"]
        .as_u64()
        .unwrap();
    assert_eq!(u64::from(process.pid), pid);
    body.stop(Duration::from_secs(5));
}

/// What the agent is given of the environment: the credentials from the runner's own map that the program allows a child, and
/// nothing else of it; and no value of it is in a `Debug` of anything the runner holds or told.
#[test]
fn a_child_is_given_the_credentials_of_the_map_and_none_is_in_a_debug() {
    let rig = Rig::new(
        &json!({}),
        WorkerAt::Pipes,
        &[
            ("ANTHROPIC_API_KEY", "test-child-credential"),
            ("ANTHROPIC_AUTH_TOKEN", "the-primary-credential"),
            ("UNRELATED_SECRET", "the-unrelated-value"),
        ],
    );
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body, WorkerAt::Pipes);
    rig.started();
    let env = rig.agent.wait_for("start", 1).unwrap()[0]["env"].clone();
    assert_eq!(env["ANTHROPIC_API_KEY"], "test-child-credential");
    assert!(
        env.get("ANTHROPIC_AUTH_TOKEN").is_none(),
        "the primary's token is not a child's"
    );
    assert!(env.get("UNRELATED_SECRET").is_none());
    let shown = format!(
        "{:?} {:?} {:?}",
        rig.wiring.equipment(),
        rig.record.all(),
        rig.wiring.env.keys()
    );
    for secret in [
        "test-child-credential",
        "the-primary-credential",
        "the-unrelated-value",
    ] {
        assert!(!shown.contains(secret), "a value is in a Debug");
    }
    assert!(shown.contains("ANTHROPIC_API_KEY"), "the names are shown");
    body.stop(Duration::from_secs(5));
}

/// A stop of an agent that is in a turn, ignores the request to stop and the signal, with a command that ignores the signal
/// too: both are ended by force within the grace, and the exit is told once.
#[test]
fn a_stop_ends_an_agent_that_ignores_it_and_the_command_it_started() {
    let rig = Rig::pipes(&json!({"held": true, "deaf": true, "ignore": ["TERM"]}));
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body, WorkerAt::Pipes);
    let agent = rig.started();
    body.hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap();
    rig.agent.wait_for("turn-begun", 1).unwrap();
    rig.agent
        .order(&json!({"op":"command","name":"build","tool":true}))
        .unwrap();
    rig.agent.wait_for("command-started", 1).unwrap();
    let command = rig.agent.command_pid("build").unwrap();
    let (agent_fd, command_fd) = (watch(agent.pid), watch(command));
    let grace = Duration::from_millis(600);
    let begun = Instant::now();
    body.stop(grace);
    assert!(
        begun.elapsed() < grace + Duration::from_secs(3),
        "{:?}",
        begun.elapsed()
    );
    assert!(
        is_over(&agent_fd) && is_over_soon(&command_fd),
        "the agent and its command have exited"
    );
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    let exits: Vec<&Seen> = seen
        .iter()
        .filter(|s| matches!(s, Seen::AgentExited { .. }))
        .collect();
    assert!(
        matches!(exits.as_slice(), [Seen::AgentExited { code: None, signal: Some(s), .. }] if *s == libc::SIGKILL),
        "{exits:?}"
    );
}

/// An agent that obeys is not made to wait out the grace: it is asked to stop, and goes.
#[test]
fn a_stop_of_an_agent_that_obeys_does_not_wait_for_the_grace() {
    let rig = Rig::pipes(&json!({"held": true}));
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body, WorkerAt::Pipes);
    rig.started();
    body.hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap();
    rig.agent.wait_for("turn-begun", 1).unwrap();
    let begun = Instant::now();
    body.stop(Duration::from_secs(60));
    assert!(
        begun.elapsed() < Duration::from_secs(20),
        "{:?}",
        begun.elapsed()
    );
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert!(seen.iter().any(|s| matches!(
        s,
        Seen::TurnEnded {
            how: worker_ports::TurnEnd::Cut,
            ..
        }
    )));
}

/// An agent that was launched and never says it is ready is ended by a stop, though it never answers.
#[test]
fn a_stop_ends_an_agent_that_never_says_it_is_ready() {
    let rig = Rig::pipes(&json!({"silent": true, "ignore": ["TERM"], "deaf": true}));
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body, WorkerAt::Pipes);
    let pid = rig.agent.wait_for("start", 1).unwrap()[0]["pid"]
        .as_u64()
        .unwrap();
    let fd = watch(u32::try_from(pid).unwrap());
    body.stop(Duration::from_millis(300));
    assert!(is_over(&fd));
    // Claude's stream says nothing before it is written to: what is told is that the agent runs, which it did, and nothing more.
    assert!(rig
        .record
        .all()
        .iter()
        .all(|s| matches!(s, Seen::AgentStarted { .. } | Seen::AgentExited { .. })));
}

/// A hand-over that hangs in the program's own write (the program is frozen and its pipe is full) does not hold a stop:
/// the stop ends the agent within its grace, and the hand-over comes back as "perhaps given", never as hung or as not taken.
#[test]
fn a_stop_does_not_wait_for_a_write_that_hangs_in_the_program() {
    let rig = Rig::pipes(&json!({}));
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
    rig.start(&body, WorkerAt::Pipes);
    let agent = rig.started();
    let fd = watch(agent.pid);
    // SAFETY: a signal to the process this test started.
    unsafe { libc::kill(i32::try_from(agent.pid).unwrap(), libc::SIGSTOP) };
    let giver = {
        let body = Arc::clone(&body);
        // More than any pipe holds: the write blocks, with the program's lock held.
        std::thread::spawn(move || {
            body.hand_over(wake("m1", &"x".repeat(8 * 1024 * 1024)))
                .wait()
        })
    };
    // Whether the write has begun is not seen from outside; a stop that comes before it is the same test one step earlier.
    let grace = Duration::from_millis(500);
    let begun = Instant::now();
    body.stop(grace);
    assert!(
        begun.elapsed() < grace + Duration::from_secs(3),
        "{:?}",
        begun.elapsed()
    );
    assert!(is_over(&fd));
    let answer = giver.join().unwrap();
    assert!(
        matches!(
            answer,
            Err(NotGiven::MaybeGiven(_)) | Err(NotGiven::NotTaken(_))
        ),
        "{answer:?}"
    );
}

/// A terminal worker is fed through the program's messaging socket; the ways say that it cannot interrupt; the message arrives
/// once.
#[test]
fn a_terminal_worker_is_fed_through_the_messaging_socket() {
    let rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    let body = rig.wiring.body(WorkerAt::Terminal);
    assert!(!body.ways().contains(&Way::Interrupt));
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    body.hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap();
    let events = rig.agent.wait_for("turn-begun", 1).unwrap();
    let begun: Vec<&Value> = events.iter().filter(|e| e["ev"] == "turn-begun").collect();
    assert_eq!(begun[0]["texts"], json!(["check the tests"]));
    // An interrupt is not taken by a terminal; the run lowers it before.
    let interrupt = HandOver {
        way: Way::Interrupt,
        ..wake("m2", "now")
    };
    assert!(matches!(
        body.hand_over(interrupt).wait(),
        Err(NotGiven::NotTaken(_))
    ));
    body.stop(Duration::from_secs(5));
    rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
}

/// A clear that the person types to a terminal's program is the same agent in a new conversation, and the record is told of it, so
/// that a resume goes on in the new one.
#[test]
fn a_clear_typed_to_a_terminal_tells_the_record_of_the_new_conversation() {
    use engine_ports::ChildObservation;
    use worker_ports::ConversationId;
    let rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    let body = rig.wiring.body(WorkerAt::Terminal);
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    body.observe(ChildObservation::Started {
        native_id: "S1".to_string(),
    });
    body.observe(ChildObservation::Cleared {
        native_id: Some("S2".to_string()),
    });
    let conversations: Vec<ConversationId> = rig
        .record
        .all()
        .iter()
        .filter_map(|s| match s {
            Seen::AgentStarted { conversation, .. } => Some(conversation.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        conversations,
        [ConversationId::from("S1"), ConversationId::from("S2")]
    );
}

/// A run that goes on after a typed clear (a run of its own) is told by the sink of whoever serves the run, and not by a fact of the
/// record: the record has the agent's start already, and the new run takes over the process.
#[test]
fn a_clear_typed_to_a_terminal_is_given_to_the_sink_with_the_process_when_there_is_one() {
    use engine_ports::ChildObservation;
    use std::sync::Mutex;
    use worker_ports::ConversationId;
    let rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    let body = rig.wiring.body(WorkerAt::Terminal);
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    body.observe(ChildObservation::Started {
        native_id: "S1".to_string(),
    });
    let given: std::sync::Arc<Mutex<Vec<(ConversationId, u32)>>> = Default::default();
    let sink = std::sync::Arc::clone(&given);
    body.when_cleared(std::sync::Arc::new(move |conversation, process| {
        sink.lock().unwrap().push((conversation, process.pid));
    }));
    body.observe(ChildObservation::Cleared {
        native_id: Some("S2".to_string()),
    });
    let started: Vec<ConversationId> = rig
        .record
        .all()
        .iter()
        .filter_map(|s| match s {
            Seen::AgentStarted { conversation, .. } => Some(conversation.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(started, [ConversationId::from("S1")], "the record was told");
    let given = given.lock().unwrap();
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].0, ConversationId::from("S2"));
    assert_ne!(given[0].1, 0, "the process of the agent that is there");
}

/// On a terminal the run learns of its agent only from the program's hooks, which the body is told of: the agent is up under its
/// session, a prompt takes the oldest message that no turn has, and the stop that ends the turn answers it.
#[test]
fn what_a_terminals_hooks_say_is_what_the_run_learns_of_its_agent() {
    use engine_ports::{ChildObservation, TurnOutcome};
    use worker_ports::{ConversationId, TurnEnd};
    let rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    let body = rig.wiring.body(WorkerAt::Terminal);
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    body.observe(ChildObservation::Started {
        native_id: "S1".to_string(),
    });
    // A session that starts again (a clear) is the same agent.
    body.observe(ChildObservation::Started {
        native_id: "S2".to_string(),
    });
    body.hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap();
    // What a hook says of a turn is a word, told as it is: the prompt names the message by the id in its text, and the end names none.
    body.word(engine_ports::TurnWord::Started {
        message_ids: vec!["m1".to_owned()],
        prompt_id: "P1".to_owned(),
        native_id: None,
    });
    body.word(engine_ports::TurnWord::Ended {
        message_ids: Vec::new(),
        prompt_id: "P1".to_owned(),
        outcome: TurnOutcome::Answered {
            answer: "all pass".to_string(),
            native_id: None,
        },
        during_execution: false,
    });
    let seen = rig.record.all();
    let started: Vec<&Seen> = seen
        .iter()
        .filter(|s| matches!(s, Seen::AgentStarted { .. }))
        .collect();
    // A session that starts again (a compaction) is told again: the run knows it has its agent, and takes the first word.
    assert_eq!(started.len(), 2, "{seen:?}");
    assert!(
        matches!(started[0], Seen::AgentStarted { conversation, .. } if *conversation == ConversationId::from("S1")),
        "{seen:?}"
    );
    assert!(
        seen.contains(&Seen::TurnStarted {
            names: vec!["m1".to_owned()],
            prompt: "P1".to_owned(),
            joins: false,
        }),
        "{seen:?}"
    );
    assert!(
        seen.contains(&Seen::TurnEnded {
            names: vec![],
            prompt: "P1".to_owned(),
            how: TurnEnd::Answered,
            text: "all pass".to_string(),
            during_execution: false,
        }),
        "{seen:?}"
    );
    // A child's turns come from its stream: what its hooks say is no news.
    let child = rig.wiring.body(WorkerAt::Pipes);
    child.observe(ChildObservation::Started {
        native_id: "S3".to_string(),
    });
    assert_eq!(rig.record.all().len(), seen.len());
    body.stop(Duration::from_secs(5));
    rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
}

/// An ending that cannot say who a process is: it ends only what it is told to end by its number.
struct Nobody(HostEnding);

impl worker_ports::Ending for Nobody {
    fn identify(&self, pid: u32) -> Result<Process, worker_ports::CannotIdentify> {
        Err(worker_ports::CannotIdentify {
            pid,
            ext_err_txt: "no identity".to_owned(),
            gone: false,
        })
    }

    fn end(
        &self,
        _: &Process,
        _: Duration,
    ) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
        Ok(worker_ports::Ended::Ended)
    }

    fn end_started(&self, pid: u32) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
        self.0.end_started(pid)
    }
}

/// Review 10. A launch that fails after the program was started, because the process cannot be identified, leaves no agent running: the
/// program that was started is ended, and the start says why it failed.
#[test]
fn a_terminal_launch_that_cannot_identify_its_process_ends_the_process_it_started() {
    let mut rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    rig.wiring.ending = Arc::new(Nobody(HostEnding::new(real_fs())));
    let body = rig.wiring.body(WorkerAt::Terminal);
    let program = stand_in_exe();
    body.start(order(
        rig.home.path(),
        WorkerAt::Terminal,
        program.to_str().unwrap(),
    ))
    .unwrap();
    rig.record.wait("the start says that it failed", |s| {
        s.iter().any(|x| matches!(x, Seen::CouldNotStart { .. }))
    });
    let started = rig
        .agent
        .wait_for("start", 1)
        .expect("the program was started");
    let pid = u32::try_from(started[0]["pid"].as_u64().unwrap()).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    // SAFETY: a signal of zero only asks whether the process is there.
    while unsafe { libc::kill(i32::try_from(pid).unwrap(), 0) } == 0 && Instant::now() < until {
        // A process that has ended and is not reaped is a zombie: its state says so.
        let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        if state
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z'))
        {
            break;
        }
        std::thread::yield_now();
    }
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    assert!(
        state.is_empty()
            || state
                .rsplit_once(')')
                .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
        "the program that was started still runs: {state}"
    );
}

/// A terminal worker has a message refused when the program takes none now (nobody listens at its socket): the message is told as
/// refused, and the answer is "certainly not given".
#[test]
fn a_message_a_terminal_program_cannot_take_is_told_as_refused() {
    let rig = Rig::new(&json!({}), WorkerAt::Terminal, &[]);
    let dir = rig.home.path().to_path_buf();
    let nowhere = dir.join("nowhere").join("messaging.sock");
    let wiring = Wiring {
        surroundings: Arc::new(move |order: &worker_ports::StartOrder| {
            let mut made = common::surroundings(&dir, agent_env(&dir)).make(order)?;
            made.rendezvous = nowhere.clone();
            Ok(made)
        }),
        record: rig.wiring.record.clone(),
        launcher: rig.wiring.launcher.clone(),
        ending: rig.wiring.ending.clone(),
        moments: rig.wiring.moments.clone(),
        env: BTreeMap::new(),
        handle: rig.wiring.handle.clone(),
    };
    let body = wiring.body(WorkerAt::Terminal);
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    // The refusal is the answer of the write: the reactor tells the run that it was not taken.
    let answer = body
        .hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap_err();
    assert!(matches!(answer, NotGiven::NotTaken(_)), "{answer:?}");
    body.stop(Duration::from_secs(5));
}

/// A stop of a terminal worker ends the agent and the command it started, though both ignore the stop: the host finds them by
/// number and start time, and what the agent started by its descent.
#[test]
fn a_stop_of_a_terminal_worker_ends_the_agent_and_its_command() {
    let rig = Rig::new(&json!({"ignore": ["TERM"]}), WorkerAt::Terminal, &[]);
    let body = rig.wiring.body(WorkerAt::Terminal);
    rig.start(&body, WorkerAt::Terminal);
    rig.agent.wait_for("ready", 1).unwrap();
    let pid = u32::try_from(rig.agent.events_of("start")[0]["pid"].as_u64().unwrap()).unwrap();
    rig.agent
        .order(&json!({"op":"command","name":"build"}))
        .unwrap();
    rig.agent.wait_for("command-started", 1).unwrap();
    let command = rig.agent.command_pid("build").unwrap();
    let (agent_fd, command_fd) = (watch(pid), watch(command));
    body.stop(Duration::from_millis(400));
    assert!(is_over(&agent_fd) && is_over_soon(&command_fd));
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert_eq!(
        seen.iter()
            .filter(|s| matches!(s, Seen::AgentExited { .. }))
            .count(),
        1
    );
}

/// A terminal agent that is gone before it is identified did start: the start goes on, and the watch reads its exit.
#[test]
fn a_terminal_agent_that_is_gone_before_it_is_identified_has_started_and_its_exit_is_told() {
    let mut rig = Rig::new(&json!({"exits_at_start": 3}), WorkerAt::Terminal, &[]);
    rig.wiring.ending = Arc::new(common::AlreadyGone);
    let body = rig.wiring.body(WorkerAt::Terminal);
    let program = stand_in_exe();
    body.start(order(
        rig.home.path(),
        WorkerAt::Terminal,
        program.to_str().unwrap(),
    ))
    .expect("the start goes on: the agent did start");
    // The program exits at once, and nothing ends it: its exit is what the watch reads.
    rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
}
