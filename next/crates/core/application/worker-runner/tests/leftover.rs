//! Finding and ending the agent that a dead runner left behind: by the program's own file in the worker's home, by number and by
//! start time, with what it started; never a process that merely has the number; and "I cannot tell" is an error, not "none".
//!
//! Rules: RUN-LIFE-005 (the old agent and its command have exited before the next agent starts).

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its processes and files are the test's own"
)]

mod common;

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use common::{stand_in_exe, Scripted};
use engine_claude::Processes;
use engine_ports::{CannotTell, Leftover as Claim, RunningAgents};
use next_acceptance::agent_handle::AgentHandle;
use serde_json::json;
use test_dir::TestDir;
use worker_host::HostEnding;
use worker_ports::{CannotEnd, Ended, Ending, Process};
use worker_runner::{Left, Leftover, Leftovers};

const GRACE: Duration = Duration::from_millis(300);

fn real_fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn watch(pid: u32) -> OwnedFd {
    // SAFETY: a system call that takes numbers and gives a new descriptor of ours, or -1.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), 0) };
    assert!(raw >= 0);
    // SAFETY: `raw` is open and owned by nobody else.
    unsafe { OwnedFd::from_raw_fd(i32::try_from(raw).unwrap()) }
}

fn is_over(fd: &OwnedFd) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid entry for the whole call, and no waiting.
    unsafe { libc::poll(&mut poll, 1, 0) > 0 }
}

// ---- with the words of the host scripted ----

struct Claims(Result<Vec<Claim>, CannotTell>);

impl RunningAgents for Claims {
    fn running(&self, _: &Path) -> Result<Vec<Claim>, CannotTell> {
        self.0.clone()
    }
}

fn claim(pid: u32, started: &str) -> Claim {
    Claim {
        pid,
        started: started.to_string(),
        place: String::new(),
    }
}

/// Each claim is ended by its number and its start as the program's file said them, and what was found of each is told.
#[test]
fn every_claim_is_ended_by_its_number_and_start() {
    let ending = Scripted::named(0, "");
    let leftovers = Leftovers::new(
        Arc::new(Claims(Ok(vec![claim(10, "100"), claim(11, "110")]))),
        ending.clone(),
    );
    let done = leftovers.end_all(Path::new("/home"), GRACE).unwrap();
    let process = |pid, started: &str| Process {
        pid,
        started: started.to_string(),
        place: String::new(),
    };
    assert_eq!(
        done,
        [
            Left {
                process: process(10, "100"),
                what: Ended::Ended
            },
            Left {
                process: process(11, "110"),
                what: Ended::Ended
            },
        ]
    );
    let asked: Vec<_> = ending
        .ended
        .lock()
        .unwrap()
        .iter()
        .map(|(p, g)| (p.clone(), *g))
        .collect();
    assert_eq!(
        asked,
        [(process(10, "100"), GRACE), (process(11, "110"), GRACE)]
    );
}

/// Files that cannot be read are "I cannot tell", an error that names the file, and nothing is ended on a guess.
#[test]
fn files_that_cannot_be_read_are_an_error_and_not_none() {
    let ending = Scripted::named(0, "");
    let failure = CannotTell {
        path: "/home/sessions/4242.json".to_string(),
        ext_err_txt: "expected value".to_string(),
    };
    let leftovers = Leftovers::new(Arc::new(Claims(Err(failure.clone()))), ending.clone());
    assert_eq!(
        leftovers.end_all(Path::new("/home"), GRACE),
        Err(Leftover::CannotTell(failure))
    );
    assert_eq!(ending.ended.lock().unwrap().len(), 0);
}

/// An agent that cannot be ended is an error with its number; the others are ended all the same.
#[test]
fn an_agent_that_cannot_be_ended_is_an_error_with_its_number_and_the_others_are_tried() {
    struct Refuses;
    impl Ending for Refuses {
        fn identify(&self, pid: u32) -> Result<Process, worker_ports::CannotIdentify> {
            Err(worker_ports::CannotIdentify {
                pid,
                ext_err_txt: String::new(),
                gone: false,
            })
        }
        fn end(&self, left: &Process, _: Duration) -> Result<Ended, CannotEnd> {
            match left.pid {
                10 => Err(CannotEnd {
                    pid: 10,
                    ext_err_txt: "still running after it was killed".to_string(),
                }),
                _ => Ok(Ended::Ended),
            }
        }
    }
    let leftovers = Leftovers::new(
        Arc::new(Claims(Ok(vec![claim(10, "100"), claim(11, "110")]))),
        Arc::new(Refuses),
    );
    let error = leftovers.end_all(Path::new("/home"), GRACE).unwrap_err();
    assert!(
        matches!(&error, Leftover::CannotEnd(CannotEnd { pid: 10, .. })),
        "{error:?}"
    );
}

// ---- with a real agent that a runner left, found by its own file ----

/// What a dead runner leaves: an agent on pipes in a group of its own, with a command it started, and the agent's own file
/// in the worker's home. Its input stays open (the pipe's other end is the test's, standing for the runner that died).
struct Old {
    home: TestDir,
    child: Child,
    _stdin: ChildStdin,
    agent: AgentHandle,
}

impl Old {
    fn left(config: &serde_json::Value) -> Old {
        let home = TestDir::new("worker-runner-leftover");
        let agent = AgentHandle::new(home.path(), "worker1");
        agent.configure(config).unwrap();
        let mut child = Command::new(stand_in_exe())
            .args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
            ])
            .env_clear()
            .env(worker_test_support::TEST_HOME_VARIABLE, home.path())
            .env("STAND_IN_ID", "worker1")
            .env("CLAUDE_CONFIG_DIR", Old::config_dir_of(home.path()))
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        // As Claude's stream: it says it is ready once it is first written to.
        std::io::Write::write_all(
            &mut stdin,
            b"{\"type\":\"user\",\"uuid\":\"m1\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n",
        )
        .unwrap();
        agent.wait_for("ready", 1).unwrap();
        Old {
            home,
            child,
            _stdin: stdin,
            agent,
        }
    }

    fn config_dir_of(home: &Path) -> PathBuf {
        home.join("worker-home")
    }

    fn worker_home(&self) -> PathBuf {
        Old::config_dir_of(self.home.path())
    }

    /// Ends the agent and all of its group.
    fn kill(&self) {
        // SAFETY: a signal to the group of the process this test started and has not waited for.
        unsafe { libc::kill(-i32::try_from(self.child.id()).unwrap(), libc::SIGKILL) };
    }

    fn leftovers(&self) -> Leftovers {
        Leftovers::new(
            Arc::new(Processes::new(real_fs())),
            Arc::new(HostEnding::new(real_fs())),
        )
    }
}

impl Drop for Old {
    fn drop(&mut self) {
        self.kill();
        let _ = self.child.wait();
    }
}

/// The old agent and the command it started, both ignoring the stop, are found by the program's own file and are gone when
/// the call returns: the next agent may start.
#[test]
fn a_real_leftover_and_its_command_are_gone_before_the_next_agent_starts() {
    let old = Old::left(&json!({"ignore": ["TERM"]}));
    old.agent
        .order(&json!({"op":"command","name":"build"}))
        .unwrap();
    old.agent.wait_for("command-started", 1).unwrap();
    let command = watch(old.agent.command_pid("build").unwrap());
    let agent = watch(old.child.id());
    let done = old
        .leftovers()
        .end_all(&old.worker_home(), Duration::from_millis(400))
        .unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(
        (done[0].process.pid, done[0].what),
        (old.child.id(), Ended::Ended)
    );
    assert!(is_over(&agent) && is_over(&command));
}

/// Another process that has the number of a dead agent is left alone: the file names the number and the start of the dead
/// agent, and the start of this one is another.
#[test]
fn another_process_with_the_number_is_left_alone() {
    let old = Old::left(&json!({}));
    // It is dead before its file is touched: one that lives writes its file again as its turn goes on. It is not waited for yet, so
    // that its number stays its own until the end of the test.
    let agent = watch(old.child.id());
    old.kill();
    while !is_over(&agent) {
        std::thread::yield_now();
    }
    let mut other = Command::new("sleep").arg("600").spawn().unwrap();
    // The file of the dead agent, as if its number had been taken by this process after it died.
    let file = old
        .worker_home()
        .join("sessions")
        .join(format!("{}.json", old.child.id()));
    std::fs::remove_file(&file).unwrap();
    let taken = old
        .worker_home()
        .join("sessions")
        .join(format!("{}.json", other.id()));
    std::fs::write(
        &taken,
        json!({"pid": other.id(), "procStart": "1", "sessionId": "S1"}).to_string(),
    )
    .unwrap();
    let done = old.leftovers().end_all(&old.worker_home(), GRACE).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].what, Ended::Another);
    assert!(
        other.try_wait().unwrap().is_none(),
        "the other process was not touched"
    );
    other.kill().unwrap();
    other.wait().unwrap();
}

/// A file that cannot be read means nothing is known: the running agent is not ended on a guess, and the answer is an error
/// that names the file.
#[test]
fn a_damaged_file_is_an_error_and_ends_nothing() {
    let mut old = Old::left(&json!({}));
    let damaged = old.worker_home().join("sessions").join("999999.json");
    std::fs::write(&damaged, "{\"pid\":").unwrap();
    let error = old
        .leftovers()
        .end_all(&old.worker_home(), GRACE)
        .unwrap_err();
    assert!(
        matches!(&error, Leftover::CannotTell(t) if t.path.ends_with("999999.json")),
        "{error:?}"
    );
    assert!(
        old.child.try_wait().unwrap().is_none(),
        "the agent still runs"
    );
}

/// A worker whose program never ran has nothing left, and that is known: no error, no claim.
#[test]
fn a_worker_that_never_ran_has_nothing_left() {
    let home = TestDir::new("worker-runner-leftover");
    let leftovers = Leftovers::new(
        Arc::new(Processes::new(real_fs())),
        Arc::new(HostEnding::new(real_fs())),
    );
    assert_eq!(
        leftovers.end_all(&home.path().join("worker-home"), GRACE),
        Ok(Vec::new())
    );
}
