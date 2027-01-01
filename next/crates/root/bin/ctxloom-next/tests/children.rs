//! The daemon starts, settles and ends the runners of children, as processes of the real program with the stand-in agent: a child that
//! is opened over the application is started, given a message, answers, is given another while it is idle, is stopped, resumed and closed;
//! and what happens when the runner, the daemon or both are killed. Every process a test starts has a home and a data directory of its
//! own and is ended by the test, also when it fails.
//!
//! Nothing waits for the clock: what is waited for tells when it is there (the agent's events, the list, a process file descriptor), and
//! each wait has a backstop that fails the test.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its processes, stores and directories are the test's own"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, SignedDuration};
use daemon_node::held;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use daemon_node::runners::HostRunners;
use file_system::Fs;
use next_acceptance::agent_handle::AgentHandle;
use process_env::EnvSnapshot;
use serde_json::json;
use session::domain::SessionEvent;
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Ending, Kind, Message, Place, Urgency, Waits};
use worker_host::{InPlace, Places, RunnerSpawner};
use worker_ports::{CallId, WorkerCall};
use worker_test_support::TEST_HOME_VARIABLE;
use worker_v2::domain::{WorkerClient, WorkerRoot};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const BACKSTOP: Duration = Duration::from_secs(30);
const LIMIT: Duration = Duration::from_secs(10);
const ORCHESTRATOR: &str = "amber-quiet-heron";
const CHILD: &str = "brisk-copper-moth";
/// The session of the child's first start.
const SESSION: &str = "brisk-copper-moth.1";
/// The name the child's session has among files, and the name the stand-in agent is told by.
const PLACE: &str = "brisk-copper-moth_1";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

fn stand_in_exe() -> PathBuf {
    std::path::Path::new(PROGRAM)
        .parent()
        .expect("the target directory")
        .join("stand-in-agent")
}

struct Fake;

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Ok(Admission {
            ways: Vec::new(),
            program: stand_in_exe().display().to_string(),
            model: String::new(),
            effort: String::new(),
            permissions: String::new(),
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: vec![],
            denied: vec![],
            servers: vec![],
            place: Place::default(),
            waits: Waits {
                start: 10,
                stop: 10,
                settle: 60,
                first_retry: 1,
                longest_retry: 300,
                give_up_after: 3600,
                ask: 0,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
            leave_out: vec![],
            library_home: String::new(),
        })
    }
}

struct Rig {
    dir: TestDir,
    places: Places,
    core: Option<NewCore>,
}

fn message(id: &str, from: &str) -> Message {
    Message {
        id: id.into(),
        text: format!("words of {id}"),
        urgency: Urgency::Wake,
        from: from.into(),
        accepted: angzarr_embedded::Timestamp::constant(1, 0),
        may_wake: true,
        place: 0,
    }
}

impl Rig {
    async fn new(name: &str) -> Rig {
        let dir = TestDir::new(name);
        std::fs::create_dir_all(dir.path().join("work")).expect("a work directory");
        let places = Places::at(dir.path().join("data")).expect("the data directory");
        let core = Rig::start_core(&dir, &places).await;
        Rig {
            dir,
            places,
            core: Some(core),
        }
    }

    fn home(dir: &TestDir) -> PathBuf {
        dir.path().join("test-home")
    }

    /// The daemon's half, in this process, starting runners of the real program as processes of their own.
    async fn start_core(dir: &TestDir, places: &Places) -> NewCore {
        let next = AtomicU8::new(1);
        let env = EnvSnapshot::of([
            ("PATH", std::ffi::OsStr::new("/usr/bin:/bin")),
            ("HOME", dir.path().as_os_str()),
            (TEST_HOME_VARIABLE, Rig::home(dir).as_os_str()),
        ]);
        let spawner = RunnerSpawner::new(
            places.clone(),
            fs(),
            PathBuf::from(PROGRAM),
            Arc::new(InPlace),
            env,
        )
        .pass(TEST_HOME_VARIABLE);
        NewCore::start_with(
            NewCoreSettings {
                file: dir.path().join("sessions.db"),
                doors: places.session_doors_dir(),
                fs: fs(),
                entropy: Arc::new(move || Ok([next.fetch_add(1, Ordering::SeqCst); 32])),
                making: Arc::new(Fake),
                held_retry: Backoff {
                    initial: SignedDuration::from_millis(50),
                    multiplier: 1.0,
                    max: SignedDuration::from_millis(50),
                    jitter: 0.0,
                },
                clock: Arc::new(worker_host::SystemClock),
                runner_wait: Duration::ZERO,
                files: Arc::new(worker_app::NoFiles),
                moments: Arc::new(worker_ports::NoMoments),
            },
            Arc::new(HostRunners::new(places.clone(), fs(), spawner)),
        )
        .await
        .expect("the new core")
    }

    /// The daemon ends and another starts on the same files; the runners go on, as they do when the daemon is killed.
    async fn restart(&mut self) {
        if let Some(core) = self.core.take() {
            core.shutdown(Duration::ZERO).await;
        }
        self.core = Some(Rig::start_core(&self.dir, &self.places).await);
    }

    fn core(&self) -> &NewCore {
        self.core.as_ref().expect("the core")
    }

    fn agent(&self) -> AgentHandle {
        AgentHandle::new(&Rig::home(&self.dir), PLACE)
    }

    /// An orchestrator that works in the work directory, and a child of it that works in the same one.
    async fn open_child(&self) {
        let work = self.dir.path().join("work").display().to_string();
        let root = |name: &str| WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(name)));
        WorkerClient::new(self.core().app())
            .open_worker(root(ORCHESTRATOR))
            .name(ORCHESTRATOR.to_owned())
            .kind(Kind::Child)
            .role("default".to_owned())
            .orchestrator("boss".to_owned())
            .orchestrator_in_container(false)
            .project(work.clone())
            .title(String::new())
            .message(message("m0", "boss"))
            .has_message(false)
            .directory(work)
            .commit(String::new())
            .may_miss(false)
            .role_exists(true)
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
            .await
            .expect("opened");
        WorkerClient::new(self.core().app())
            .open_child(root(ORCHESTRATOR))
            .name(CHILD.to_owned())
            .role("default".to_owned())
            .message(message("first", ORCHESTRATOR))
            .title(String::new())
            .commit(String::new())
            .same_directory(true)
            .may_miss(false)
            .role_exists(true)
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([2; 16])).within(LIMIT))
            .await
            .expect("a child is wanted");
    }

    /// A call of the person's door on the child.
    async fn call(&self, id: &str, what: WorkerCall) {
        self.core()
            .worker_keeper()
            .call(CallId::from(id), what)
            .await
            .unwrap_or_else(|e| panic!("{id}: {e:?}"));
    }

    async fn agent_did(&self, event: &'static str, count: usize) {
        let agent = self.agent();
        let waited = tokio::task::spawn_blocking(move || agent.wait_for(event, count))
            .await
            .expect("joined");
        if let Err(e) = waited {
            let events: Vec<String> = self
                .session_events()
                .await
                .iter()
                .map(|e| format!("{e:?}").chars().take(200).collect())
                .collect();
            let tree = std::process::Command::new("find")
                .arg(self.dir.path().join("data"))
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            panic!(
                "{tree}\n{e}\nthe runner {:?} said:\n{}\nthe agent: {:?}\nthe session: {events:#?}\nthe list: {:?}\nsleeping on the clock until: {:?}",
                self.runner(),
                self.log(),
                self.agent().events(),
                self.core().views().list().await,
                worker_test_support::SharedClock::open(&Rig::home(&self.dir)).map(|c| c.dues())
            );
        }
    }

    /// What the child's runners said on their output, over all their lives.
    fn log(&self) -> String {
        let worker = held::place_of(SESSION);
        self.places
            .runner_log(&worker)
            .ok()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .unwrap_or_default()
    }

    /// The pids of the agents that were started.
    fn agents(&self) -> Vec<u32> {
        self.agent()
            .events_of("start")
            .iter()
            .filter_map(|e| e["pid"].as_u64().and_then(|p| u32::try_from(p).ok()))
            .collect()
    }

    /// The process that holds the child's runner lock, by what it wrote of itself.
    fn runner(&self) -> Option<u32> {
        held::holder(&*fs(), &self.places, &held::place_of(SESSION)).map(|h| h.who.pid)
    }

    /// How many times the agents were given the text, over all their lives.
    fn given(&self, text: &str) -> usize {
        self.agent()
            .events_of("received")
            .iter()
            .filter(|e| e["text"] == text)
            .count()
    }

    async fn session_events(&self) -> Vec<SessionEvent> {
        let core = self.core();
        core.app()
            .events(&Cover {
                aggregate: "session".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
                edition: None,
            })
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect()
    }

    /// Until the session has recorded that the run started: only then is a free lock a lost runner (in "starting" it means nothing, and
    /// only the time counts). Nothing tells the test when, so the record is looked at, at a backstop's pace.
    async fn run_started(&self) {
        let waited = tokio::time::timeout(BACKSTOP, async {
            while !self
                .session_events()
                .await
                .iter()
                .any(|e| matches!(e, SessionEvent::RunStarted(_)))
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(waited.is_ok(), "the run never started");
    }

    /// The state of the child's session in the list, once it is `state`.
    async fn listed_as(&self, state: &str) {
        let waited = tokio::time::timeout(
            BACKSTOP,
            self.core().views().until(|rows| {
                rows.iter()
                    .any(|r| r.session == SESSION && r.state == state)
            }),
        )
        .await;
        assert!(
            waited.is_ok(),
            "never listed as {state}: {:?}",
            self.core().views().list().await
        );
    }

    /// Nothing of the test is left: no agent, no runner.
    async fn assert_nothing_left(&self, what: &str) {
        for pid in self.agents() {
            assert!(gone(pid).await, "{what}: the agent {pid} is left");
        }
        if let Some(pid) = self.runner() {
            assert!(gone(pid).await, "{what}: the runner {pid} is left");
        }
    }

    async fn end(mut self) {
        if let Some(pid) = self.runner() {
            kill(pid);
        }
        for pid in self.agents() {
            kill(pid);
        }
        if let Some(core) = self.core.take() {
            core.shutdown(Duration::ZERO).await;
        }
        drop(self.dir);
    }
}

fn kill(pid: u32) {
    // SAFETY: a signal to a process that this test started (its runner or its stand-in agent), by its number, if it is still there.
    unsafe { libc::kill(i32::try_from(pid).unwrap_or(0), libc::SIGKILL) };
}

/// Whether the process is there.
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process can be signalled.
    let sent = unsafe { libc::kill(i32::try_from(pid).unwrap_or(0), 0) };
    if sent != 0 {
        return false;
    }
    // A process that ended and has not been waited for is a zombie, which is gone for our purposes.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit(')')
                .next()
                .map(|rest| rest.trim_start().starts_with('Z'))
        })
        .is_some_and(|zombie| !zombie)
}

/// Blocks, off the runtime's threads, until the process is gone, by its process file descriptor: no polling.
async fn gone(pid: u32) -> bool {
    tokio::task::spawn_blocking(move || {
        // SAFETY: `pidfd_open` takes a number and flags and returns a descriptor or -1; nothing is shared.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_pidfd_open,
                libc::pid_t::try_from(pid).unwrap_or(0),
                0,
            )
        };
        if fd < 0 {
            return !alive(pid);
        }
        let mut poll = libc::pollfd {
            fd: i32::try_from(fd).unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = i32::try_from(BACKSTOP.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one valid `pollfd`, which lives through the call; the descriptor is closed after.
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        // SAFETY: the descriptor was opened above and is not used again.
        unsafe { libc::close(poll.fd) };
        ready > 0 || !alive(pid)
    })
    .await
    .expect("joined")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_is_started_answers_takes_a_message_while_idle_and_is_stopped_resumed_and_closed() {
    let rig = Rig::new("children-life").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;

    // Started by the daemon, given its first message, and it answers.
    rig.agent_did("turn-begun", 1).await;
    assert_eq!(rig.given("words of first"), 1);
    rig.agent().write("one").expect("written");
    rig.agent().end_turn().expect("ended");
    rig.agent_did("turn-ended", 1).await;
    rig.listed_as("idle").await;

    // A message while it is idle: the agent takes it once.
    rig.call(
        "send-1",
        WorkerCall::Send {
            worker: CHILD.into(),
            text: "second".into(),
            way: String::new(),
        },
    )
    .await;
    rig.agent_did("turn-begun", 2).await;
    rig.agent().end_turn().expect("ended");
    rig.agent_did("turn-ended", 2).await;
    assert_eq!(rig.given("second"), 1);

    // Stopped: the agent and the runner are gone, and the list says so.
    let (first_runner, first_agents) = (rig.runner().expect("a runner"), rig.agents());
    rig.call(
        "stop-1",
        WorkerCall::Stop {
            worker: CHILD.into(),
        },
    )
    .await;
    assert!(gone(first_runner).await, "the runner is left");
    rig.assert_nothing_left("stopped").await;

    // Resumed: a new runner, a new agent, and nothing is given twice.
    rig.call(
        "resume-1",
        WorkerCall::Resume {
            worker: CHILD.into(),
            may_miss: false,
        },
    )
    .await;
    rig.agent_did("start", 2).await;
    assert_ne!(rig.runner(), Some(first_runner));
    assert_eq!(rig.agents().len(), first_agents.len() + 1);
    assert_eq!(rig.given("second"), 1, "nothing is given twice");
    assert_eq!(rig.given("words of first"), 1, "nothing is given twice");

    // Closed: everything is gone.
    rig.call(
        "close-1",
        WorkerCall::Close {
            worker: CHILD.into(),
            with_children: false,
        },
    )
    .await;
    rig.assert_nothing_left("closed").await;
    let events = rig.session_events().await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::SessionEnded(_))),
        "{events:?}"
    );
    rig.end().await;
}

/// How a run of the child ended, from what the session recorded.
fn ends(events: &[SessionEvent]) -> Vec<Ending> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::RunEnded(ended) => Some(ended.how),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_killed_in_its_turn_is_noticed_its_agent_is_ended_and_the_child_goes_on() {
    let rig = Rig::new("children-runner-killed").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    // The turn is on record when the runner is killed: the daemon has been told that the agent works.
    rig.listed_as("working").await;
    rig.run_started().await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    assert_eq!(agents.len(), 1);
    kill(runner);
    // The daemon finds the lock free, a runner settles the run: the agent that was left is ended.
    let ended = gone(agents[0]).await;
    assert!(
        ended,
        "the agent was left: {:?}\n{}",
        rig.session_events().await,
        rig.log()
    );
    // The child goes on in a new run, with a new agent; the turn that was cut is its own to go on with.
    rig.agent_did("start", 2).await;
    // Its conversation holds the message, and the program goes on with the turn that was cut, by its own way: the message is not given
    // again, and the turn finishes.
    rig.agent_did("turn-continued", 1).await;
    assert_eq!(rig.given("words of first"), 1, "nothing is given twice");
    rig.agent().write("done").expect("written");
    rig.agent().end_turn().expect("ended");
    rig.agent_did("turn-ended", 1).await;
    rig.listed_as("idle").await;
    let events = rig.session_events().await;
    assert!(ends(&events).contains(&Ending::RunnerLost), "{events:?}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::RunnerLost(_))),
        "{events:?}"
    );
    rig.end().await;
}

/// A one-off request's runner is the person's own command, and the daemon did not start it: its loss is noticed all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_command_that_is_killed_in_its_turn_with_an_ask_open_is_settled_and_its_session_is_over(
) {
    use worker_ports::OpenSession;
    const ONE: &str = "call-1";
    let dir = TestDir::new("children-one-off-killed");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).expect("a work directory");
    let places = Places::at(dir.path().join("data")).expect("the data directory");
    let core = Rig::start_core(&dir, &places).await;
    let agent = AgentHandle::new(&Rig::home(&dir), ONE);
    agent.configure(&json!({"held": true})).expect("planned");
    let opened = core
        .keeper()
        .open_session(
            CallId::from(ONE),
            OpenSession {
                role: "default".into(),
                directory: work.clone(),
                text: "check the tests".into(),
                degraded: false,
            },
        )
        .await
        .expect("opened");
    let log = std::fs::File::create(dir.path().join("command.log")).expect("a log");
    let mut command = std::process::Command::new(PROGRAM)
        .args(["session-runner", ONE, &opened.run])
        .arg(&work)
        .arg("--data")
        .arg(dir.path().join("data"))
        .arg("--record")
        .arg(&opened.record)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.path())
        .env(TEST_HOME_VARIABLE, Rig::home(&dir))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(log)
        .spawn()
        .expect("the command starts");
    let waited = |event: &'static str| {
        let agent = AgentHandle::new(&Rig::home(&dir), ONE);
        async move {
            tokio::task::spawn_blocking(move || agent.wait_for(event, 1))
                .await
                .expect("joined")
                .unwrap_or_else(|e| panic!("{e}"));
        }
    };
    waited("turn-begun").await;
    agent
        .order(&json!({"op":"ask","tool":"Bash","input":{"command":"ls"}}))
        .expect("ordered");
    waited("asking").await;
    let ask_listed = tokio::time::timeout(BACKSTOP, async {
        loop {
            let entries = core.keeper().list_inbox(false).await.expect("the inbox");
            if !entries.is_empty() {
                return entries.len();
            }
            // The inbox follows the run over the door: each change of the list is a look.
            let _ = core.views().until(|_| true).await;
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(ask_listed, Ok(1), "the ask is in the inbox");
    let agents: Vec<u32> = agent
        .events_of("start")
        .iter()
        .filter_map(|e| e["pid"].as_u64().and_then(|p| u32::try_from(p).ok()))
        .collect();
    let record = places
        .session_doors_dir()
        .join(format!("{}.door", opened.run));
    assert!(record.exists(), "the key stands");
    // The session has recorded that the run started.
    tokio::time::timeout(BACKSTOP, async {
        loop {
            let started = core
                .app()
                .events(&Cover {
                    aggregate: "session".to_owned(),
                    root: Some(Uuid::from_bytes(worker_rules::session_root(ONE))),
                    edition: None,
                })
                .await
                .unwrap_or_default()
                .iter()
                .filter_map(angzarr_embedded::angzarr_router::page_event)
                .filter_map(|any| SessionEvent::from_any(any).ok())
                .any(|e| matches!(e, SessionEvent::RunStarted(_)));
            if started {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the run started");
    // The command is killed in its turn.
    command.kill().expect("killed");
    let _ = command.wait();
    for pid in &agents {
        assert!(gone(*pid).await, "the agent {pid} is left");
    }
    // The daemon found the lock free; a runner that the daemon started settled the run; the key goes with the end of the session. Nothing
    // tells the test when: the file is looked at, at a backstop's pace.
    let taken_back = tokio::time::timeout(BACKSTOP, async {
        while record.exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    if taken_back.is_err() {
        let log = std::fs::read_to_string(places.runner_log(&held::place_of(ONE)).unwrap())
            .unwrap_or_default();
        let events = core
            .app()
            .events(&Cover {
                aggregate: "session".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::session_root(ONE))),
                edition: None,
            })
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .map(|e| format!("{e:?}").chars().take(150).collect::<String>())
            .collect::<Vec<_>>();
        panic!(
            "the key is not gone\n{log}\n{events:#?}\n{:?}\n{:?}",
            core.views().list().await,
            held::holder(&*fs(), &places, &held::place_of(ONE))
        );
    }
    let events = {
        core.app()
            .events(&Cover {
                aggregate: "session".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::session_root(ONE))),
                edition: None,
            })
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect::<Vec<_>>()
    };
    assert_eq!(ends(&events), vec![Ending::RunnerLost], "{events:?}");
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::StartWanted(_)))
            .count(),
        1,
        "not started again: {events:?}"
    );
    assert!(
        core.keeper()
            .list_inbox(false)
            .await
            .expect("the inbox")
            .is_empty(),
        "the entry is closed"
    );
    core.views()
        .until(|rows| rows.iter().any(|r| r.session == ONE && r.state == "ended"))
        .await
        .expect("the list");
    core.shutdown(Duration::ZERO).await;
}

/// Wakes the runners that wait on the clock of the test home (they attach again after a pause): the clock is moved, nothing sleeps.
async fn wake_runners(rig: &Rig) {
    let home = Rig::home(&rig.dir);
    tokio::task::spawn_blocking(move || {
        let clock = worker_test_support::SharedClock::open(&home).expect("the clock");
        clock.wait_for_sleepers(1).expect("a sleeper");
        clock.advance(Duration::from_secs(2)).expect("advanced");
    })
    .await
    .expect("joined");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_ends_in_the_childs_turn_finds_the_runner_again_and_the_turn_ends_once() {
    let mut rig = Rig::new("children-daemon-killed").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    rig.restart().await;
    wake_runners(&rig).await;
    // The same runner and the same agent go on; the turn ends, and the new daemon is told.
    rig.agent().write("one").expect("written");
    rig.agent().end_turn().expect("ended");
    rig.agent_did("turn-ended", 1).await;
    rig.listed_as("idle").await;
    assert_eq!(rig.runner(), Some(runner), "the runner went on");
    assert_eq!(rig.agents(), agents, "no new agent");
    assert_eq!(rig.given("words of first"), 1, "nothing is given twice");
    // Stopped by the new daemon: nothing is left.
    rig.call(
        "stop-1",
        WorkerCall::Stop {
            worker: CHILD.into(),
        },
    )
    .await;
    assert!(gone(runner).await, "the runner is left");
    rig.assert_nothing_left("stopped").await;
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_killed_while_the_daemon_is_away_is_found_at_the_daemons_start() {
    let mut rig = Rig::new("children-both-killed").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    // Both are gone: the daemon is away when the runner is killed.
    if let Some(core) = rig.core.take() {
        core.shutdown(Duration::ZERO).await;
    }
    kill(runner);
    assert!(gone(runner).await);
    rig.core = Some(Rig::start_core(&rig.dir, &rig.places).await);
    // The new daemon looks at the run that lives, finds its lock free, and a runner settles it: the agent is ended, a new run goes on.
    assert!(gone(agents[0]).await, "the agent was left");
    rig.agent_did("start", 2).await;
    rig.agent_did("turn-continued", 1).await;
    assert_eq!(rig.given("words of first"), 1, "nothing is given twice");
    let events = rig.session_events().await;
    assert_eq!(ends(&events), vec![Ending::RunnerLost], "{events:?}");
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_whose_file_is_not_there_is_not_resumed_a_new_one_is_started() {
    let mut rig = Rig::new("children-no-conversation").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    let file = rig.agent().events_of("conversation-file")[0]["path"]
        .as_str()
        .map(PathBuf::from)
        .expect("the conversation file");
    if let Some(core) = rig.core.take() {
        core.shutdown(Duration::ZERO).await;
    }
    kill(runner);
    assert!(gone(runner).await);
    // What the program wrote of the conversation is not there when the run is begun again.
    std::fs::remove_file(&file).expect("removed");
    rig.core = Some(Rig::start_core(&rig.dir, &rig.places).await);
    assert!(gone(agents[0]).await, "the agent was left");
    rig.agent_did("start", 2).await;
    let starts = rig.agent().events_of("start");
    let args: Vec<String> = starts[1]["args"]
        .as_array()
        .expect("the arguments")
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    assert!(
        !args.contains(&"--resume".to_owned()),
        "a conversation that is not there is resumed: {args:?}"
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_settles_and_is_lost_itself_is_noticed_and_another_settles() {
    let rig = Rig::new("children-settler-killed").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    // The first runner that settles is killed as it begins; its lock is free again, and nothing else tells.
    worker_test_support::TestMoments::open(&Rig::home(&rig.dir))
        .expect("moments")
        .kill("runner-settling")
        .expect("the kill is set");
    kill(runner);
    assert!(gone(agents[0]).await, "the agent was left");
    rig.agent_did("start", 2).await;
    let events = rig.session_events().await;
    let lost = events
        .iter()
        .filter(|e| matches!(e, SessionEvent::RunnerLost(_)))
        .count();
    assert_eq!(
        lost, 2,
        "the loss of the settling runner is told: {events:?}"
    );
    assert_eq!(ends(&events), vec![Ending::RunnerLost], "{events:?}");
    rig.end().await;
}

/// A runner that is killed after its agent started and before the run was told to the daemon: the agent is left, and nobody has said the
/// run runs. When the time of the start is over, the daemon finds that a runner of the run came, and has it settled: the agent that was
/// left is ended before another starts, and the message is given to that one, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_after_its_agent_started_is_settled_when_its_time_is_over_and_no_two_agents_live(
) {
    let rig = Rig::new("children-killed-in-start").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    worker_test_support::TestMoments::open(&Rig::home(&rig.dir))
        .expect("moments")
        .kill("hand-over-before-write")
        .expect("the kill is set");
    rig.open_child().await;
    rig.agent_did("start", 1).await;
    let first = rig.agents();
    assert!(
        gone(first[0]).await,
        "the agent was left beside its successor"
    );
    rig.agent_did("start", 2).await;
    rig.agent_did("turn-begun", 1).await;
    assert_eq!(rig.given("words of first"), 1, "nothing is given twice");
    let live = rig.agents().into_iter().filter(|pid| alive(*pid)).count();
    assert_eq!(live, 1, "one agent for the session");
    rig.end().await;
}

/// A runner for a later run that waits for the lock of the run before leaves when its time is over, and one whose record is gone leaves
/// at once: neither takes the lock of a run that is over.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_waits_for_the_lock_leaves_when_its_time_is_over_and_one_without_a_record_leaves_at_once(
) {
    use worker_ports::RunnerLock as _;
    let rig = Rig::new("children-late-runner").await;
    let worker = held::place_of(SESSION);
    std::fs::create_dir_all(rig.places.worker_dir(&worker).expect("a place")).expect("made");
    // Somebody else holds the lock: the run before.
    let locks = worker_host::FileLocks::new(rig.places.clone(), fs());
    let _held = locks.take(&worker).expect("the lock");
    let record = rig.dir.path().join("a.door");
    std::fs::write(&record, "x").expect("a record");
    let clock = worker_test_support::SharedClock::open(&Rig::home(&rig.dir)).expect("clock");
    use worker_ports::Clock as _;
    let until = i64::try_from(clock.now().since_epoch().as_secs()).expect("seconds") + 10;
    let runner = |record: &std::path::Path, until: i64| {
        std::process::Command::new(PROGRAM)
            .args(["session-runner", SESSION, "brisk-copper-moth.1.2"])
            .arg(rig.dir.path().join("work"))
            .arg("--data")
            .arg(rig.dir.path().join("data"))
            .arg("--record")
            .arg(record)
            .args(["--child", "--until", &until.to_string()])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", rig.dir.path())
            .env(TEST_HOME_VARIABLE, Rig::home(&rig.dir))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(
                std::fs::File::create(rig.dir.path().join(format!("late-{until}.log")))
                    .expect("a log"),
            )
            .spawn()
            .expect("the runner starts")
    };
    // Its time is over: the test moves the clock, and nothing sleeps.
    let mut late = runner(&record, until);
    let home = Rig::home(&rig.dir);
    tokio::task::spawn_blocking(move || {
        let clock = worker_test_support::SharedClock::open(&home).expect("clock");
        clock.wait_for_sleepers(1).expect("a sleeper");
        clock.advance(Duration::from_secs(20)).expect("advanced");
    })
    .await
    .expect("joined");
    let status = tokio::task::spawn_blocking(move || late.wait().expect("waited"))
        .await
        .expect("joined");
    assert!(
        status.success(),
        "{status:?}: {}",
        std::fs::read_to_string(rig.dir.path().join(format!("late-{until}.log")))
            .unwrap_or_default()
    );
    // Its record is gone: it leaves without waiting.
    let mut gone_record = runner(&rig.dir.path().join("missing.door"), until + 1000);
    let status = tokio::task::spawn_blocking(move || gone_record.wait().expect("waited"))
        .await
        .expect("joined");
    assert!(status.success(), "{status:?}");
    drop(_held);
    rig.end().await;
}

/// A runner may say, of its own session, that the agent that was left cannot be ended (`RecordNotSettled`): the door lets it through, and
/// the session gives the run up with where the old agent runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_cannot_end_the_old_agent_says_so_to_its_own_session() {
    use runner_wire_grpc::GrpcReports;
    use session::domain::{SessionClient, SessionRoot};
    let rig = Rig::new("children-not-settled").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    // The settling runner is held where it begins, so that the session is settling when the fact comes.
    worker_test_support::TestMoments::open(&Rig::home(&rig.dir))
        .expect("moments")
        .hold("runner-settling")
        .expect("the hold is set");
    let runner = rig.runner().expect("a runner");
    kill(runner);
    worker_test_support::TestMoments::open(&Rig::home(&rig.dir))
        .expect("moments")
        .wait_held("runner-settling", 1)
        .expect("a settling runner is held");
    let told = SessionClient::new(GrpcReports::for_session(
        fs(),
        rig.places
            .session_doors_dir()
            .join("brisk-copper-moth.1.1.door"),
        SESSION,
    ))
    .record_not_settled(SessionRoot::of(Uuid::from_bytes(
        worker_rules::session_root(SESSION),
    )))
    .run("brisk-copper-moth.1.1")
    .r#where("process 1 on this machine")
    .send_with(angzarr_embedded::SendOptions::new("not-settled").within(LIMIT))
    .await;
    assert!(told.is_ok(), "{told:?}");
    let events = rig.session_events().await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::SessionGivenUp(g) if g.r#where == "process 1 on this machine")),
        "{events:?}"
    );
    rig.end().await;
}

/// A store that cannot be opened is no reason to say nothing: the settling runner tells the end of the run, and that the store is
/// damaged.
#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_cannot_be_opened_is_told_as_damaged_with_the_end_of_the_run() {
    let mut rig = Rig::new("children-damaged").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    rig.run_started().await;
    let runner = rig.runner().expect("a runner");
    if let Some(core) = rig.core.take() {
        core.shutdown(Duration::ZERO).await;
    }
    kill(runner);
    assert!(gone(runner).await);
    let store = rig
        .places
        .run_store(&held::place_of(SESSION), "brisk-copper-moth.1.1")
        .expect("the store");
    for file in [
        store.clone(),
        store.with_extension("db-wal"),
        store.with_extension("db-shm"),
    ] {
        let _ = std::fs::remove_file(file);
    }
    std::fs::write(
        &store,
        b"this is not a database, and it is long enough to be a header of one",
    )
    .expect("spoiled");
    rig.core = Some(Rig::start_core(&rig.dir, &rig.places).await);
    let damaged = tokio::time::timeout(BACKSTOP, async {
        loop {
            let events = rig.session_events().await;
            if let Some(ended) = events.iter().find_map(|e| match e {
                SessionEvent::RunEnded(ended) => Some(ended.clone()),
                _ => None,
            }) {
                return ended;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the end is told");
    assert!(damaged.store_damaged, "{damaged:?}");
    // The file is told, so that the daemon can move it; the words of the error are beside it.
    assert_eq!(
        damaged.unreadable,
        store.display().to_string(),
        "{damaged:?}"
    );
    assert!(!damaged.problem.is_empty(), "{damaged:?}");
    rig.end().await;
}

/// `daemon stop --with-agents` counts the children of the new core and stops them: their agents and runners are gone, and the answer
/// says how many were ended; without the agents they are only counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_of_all_agents_counts_and_ends_the_children_of_the_new_core() {
    let rig = Rig::new("children-stop-all").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    rig.open_child().await;
    rig.agent_did("turn-begun", 1).await;
    rig.listed_as("working").await;
    let (runner, agents) = (rig.runner().expect("a runner"), rig.agents());
    let counted = rig
        .core()
        .keeper()
        .stop_all(CallId::from("stop-all-1"), false)
        .await
        .expect("counted");
    assert!(counted.running >= 1 && counted.ended == 0, "{counted:?}");
    assert!(
        alive(agents[0]) && alive(runner),
        "nothing is ended by a count"
    );
    let stopped = rig
        .core()
        .keeper()
        .stop_all(CallId::from("stop-all-2"), true)
        .await
        .expect("stopped");
    assert!(stopped.ended >= 1 && stopped.running == 0, "{stopped:?}");
    assert!(gone(agents[0]).await, "the agent of the child is left");
    assert!(gone(runner).await, "the runner of the child is left");
    rig.end().await;
}
