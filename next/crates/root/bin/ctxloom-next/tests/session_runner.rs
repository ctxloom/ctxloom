//! The runner of a one-off request of the new core as a PROCESS of its own, against the daemon's own half in this process, with the
//! stand-in agent: what happens when the runner is killed (SIGKILL, at a named moment, with the agent running), when it is told to
//! stop (a terminate), and when an ask of the agent is not answered in time (the clock of the test home is moved by the test).
//!
//! Every process a test starts is ended by the test, also when it fails. Nothing waits for the clock: what is waited for tells when it is
//! there, and the waits have a backstop that fails the test.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its processes, stores and directories are the test's own"
)]

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, SignedDuration};
use daemon_node::new_core::{NewCore, NewCoreSettings};
use file_system::Fs;
use next_acceptance::agent_handle::AgentHandle;
use serde_json::json;
use session::domain::SessionEvent;
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use words_v2::domain::{Ending, Place, Waits};
use worker_host::Places;
use worker_ports::{CallId, OpenSession, SessionOpened};
use worker_test_support::{SharedClock, TestMoments, TEST_HOME_VARIABLE};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const SESSION: &str = "call-1";
const BACKSTOP: Duration = Duration::from_secs(60);

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

fn stand_in_exe() -> std::path::PathBuf {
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
            library_home: String::new(),
            leave_out: Vec::new(),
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
                start: 120,
                stop: 10,
                settle: 60,
                first_retry: 5,
                longest_retry: 300,
                give_up_after: 3600,
                ask: 0,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
        })
    }
}

struct Rig {
    dir: TestDir,
    core: Option<NewCore>,
    opened: SessionOpened,
    children: Mutex<Vec<Child>>,
}

impl Rig {
    async fn new(name: &str) -> Rig {
        let dir = TestDir::new(name);
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).expect("a work directory");
        let places = Places::at(dir.path().join("data")).expect("the data directory");
        let next = AtomicU8::new(1);
        let core = NewCore::start(NewCoreSettings {
            file: dir.path().join("sessions.db"),
            doors: places.runner_doors_dir(),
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
            runner_wait: std::time::Duration::from_secs(30),
            files: std::sync::Arc::new(worker_app::NoFiles),
            moments: Arc::new(worker_ports::NoMoments),
        })
        .await
        .expect("the new core");
        let opened = core
            .keeper()
            .open_session(
                CallId::from(SESSION),
                OpenSession {
                    role: "default".into(),
                    directory: work,
                    text: "check the tests".into(),
                    degraded: false,
                },
            )
            .await
            .expect("opened");
        Rig {
            dir,
            core: Some(core),
            opened,
            children: Mutex::new(Vec::new()),
        }
    }

    fn home(&self) -> std::path::PathBuf {
        self.dir.path().join("test-home")
    }

    fn agent(&self) -> AgentHandle {
        AgentHandle::new(&self.home(), SESSION)
    }

    /// A runner of the session, a process: nothing of the machine's but a path and a home of its own.
    fn runner(&self) -> u32 {
        let log = std::fs::File::create(self.dir.path().join(format!(
            "runner-{}.log",
            self.children.lock().unwrap().len()
        )))
        .expect("a log");
        let child = Command::new(PROGRAM)
            .args(["session-runner", SESSION, &self.opened.run])
            .arg(self.dir.path().join("work"))
            .arg("--data")
            .arg(self.dir.path().join("data"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(TEST_HOME_VARIABLE, self.home())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("the runner starts");
        let pid = child.id();
        self.children.lock().unwrap().push(child);
        pid
    }

    /// Waits, off the runtime's threads, until the runner `pid` has ended, and says how.
    async fn ended(&self, pid: u32) -> std::process::ExitStatus {
        let mut child = {
            let mut children = self.children.lock().unwrap();
            let at = children
                .iter()
                .position(|c| c.id() == pid)
                .expect("a runner of this test");
            children.remove(at)
        };
        tokio::task::spawn_blocking(move || child.wait().expect("waited"))
            .await
            .expect("joined")
    }

    async fn agent_did(&self, event: &'static str) {
        let agent = self.agent();
        tokio::task::spawn_blocking(move || agent.wait_for(event, 1))
            .await
            .expect("joined")
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// The pids of the agents that were started.
    fn agents(&self) -> Vec<u32> {
        self.agent()
            .events_of("start")
            .iter()
            .filter_map(|e| e["pid"].as_u64().and_then(|p| u32::try_from(p).ok()))
            .collect()
    }

    async fn session_events(&self) -> Vec<SessionEvent> {
        let core = self.core.as_ref().expect("the core");
        core.app().quiet().await;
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

    async fn end(mut self) {
        for child in self.children.lock().unwrap().iter_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for pid in self.agents() {
            // SAFETY: a signal to a process of this test's own stand-in agents, which are gone if the test passed.
            unsafe { libc::kill(i32::try_from(pid).unwrap_or(0), libc::SIGKILL) };
        }
        if let Some(core) = self.core.take() {
            core.shutdown(Duration::ZERO).await;
        }
        drop(self.dir);
    }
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

fn run_ended(events: &[SessionEvent]) -> Option<session::domain::RunEnded> {
    events.iter().find_map(|e| match e {
        SessionEvent::RunEnded(ended) => Some(ended.clone()),
        _ => None,
    })
}

fn session_ended(events: &[SessionEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, SessionEvent::SessionEnded(_)))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_killed_is_replaced_by_one_that_ends_what_it_left_and_settles_the_run() {
    // Each at a moment of its own, with the agent held in its turn: before the program is launched, before the text is written to it,
    // and after, when its turn runs.
    for moment in [
        "start-before-launch",
        "hand-over-before-write",
        "hand-over-after-write",
    ] {
        let rig = Rig::new(&format!("runner-killed-{moment}")).await;
        rig.agent()
            .configure(&json!({"held": true}))
            .expect("planned");
        TestMoments::open(&rig.home())
            .expect("moments")
            .kill(moment)
            .expect("the kill is set");
        let first = rig.runner();
        let status = rig.ended(first).await;
        assert!(!status.success(), "{moment}: {status:?}");
        // What it left: after the text was written, the agent is in its turn, with nobody to answer to.
        let left = rig.agents();
        if moment == "hand-over-after-write" {
            assert_eq!(left.len(), 1, "{moment}");
            assert!(alive(left[0]), "{moment}: the agent went with its runner");
        }
        // Another runner: it ends the agent first, cuts its turn, and the run is lost.
        let second = rig.runner();
        let status = rig.ended(second).await;
        assert!(status.success(), "{moment}: {status:?}");
        for pid in rig.agents() {
            assert!(gone(pid).await, "{moment}: the agent {pid} is left");
        }
        let events = rig.session_events().await;
        let ended = run_ended(&events).unwrap_or_else(|| panic!("{moment}: {events:?}"));
        assert_eq!(ended.how, Ending::RunnerLost, "{moment}");
        assert_eq!(session_ended(&events), 1, "{moment}");
        rig.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminate_is_a_stop_the_agent_with_all_it_started_goes_and_the_run_ends_as_stopped() {
    let rig = Rig::new("runner-terminate").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let runner = rig.runner();
    rig.agent_did("turn-begun").await;
    // SAFETY: a signal to the runner this test started.
    unsafe { libc::kill(i32::try_from(runner).unwrap_or(0), libc::SIGTERM) };
    let status = rig.ended(runner).await;
    assert!(status.success(), "{status:?}");
    for pid in rig.agents() {
        assert!(gone(pid).await, "the agent {pid} is left");
    }
    let events = rig.session_events().await;
    assert_eq!(
        run_ended(&events).map(|e| e.how),
        Some(Ending::Stopped),
        "{events:?}"
    );
    assert_eq!(session_ended(&events), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_that_nobody_answers_in_five_minutes_ends_the_request_at_it() {
    let rig = Rig::new("runner-ask").await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let runner = rig.runner();
    rig.agent_did("turn-begun").await;
    rig.agent()
        .order(&json!({"op":"ask","tool":"Bash","input":{"command":"ls"}}))
        .expect("ordered");
    rig.agent_did("asking").await;
    // The ask is on record and its time is armed on the clock of the test home when something sleeps on it; the test moves the clock
    // by the five minutes and nothing waits for them.
    let home = rig.home();
    tokio::task::spawn_blocking(move || {
        let clock = SharedClock::open(&home).expect("the clock");
        clock.wait_for_sleepers(1).expect("a sleeper");
        clock.advance(Duration::from_secs(300)).expect("advanced");
    })
    .await
    .expect("joined");
    let status = rig.ended(runner).await;
    assert!(status.success(), "{status:?}");
    for pid in rig.agents() {
        assert!(gone(pid).await, "the agent {pid} is left");
    }
    let events = rig.session_events().await;
    assert_eq!(
        run_ended(&events).map(|e| e.how),
        Some(Ending::AskUnanswered),
        "{events:?}"
    );
    assert_eq!(session_ended(&events), 1);
    rig.end().await;
}
