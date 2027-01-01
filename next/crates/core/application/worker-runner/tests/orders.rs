//! Orders that the other tests leave to luck, each forced by a held moment or a scripted line: an agent's garbled line, a record that
//! hangs when it is told the agent's exit.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its threads and files are the test's own"
)]

mod common;

use std::sync::Arc;

use common::{agent_env, order, runtime, surroundings, Recorder, Scripted, Wiring};
use engine_ports::{scripted_process, Handing, SCRIPTED_PID};
use serde_json::json;
use test_dir::TestDir;
use worker_ports::{AgentBody, RecordError, RunRecord, Seen, WorkerAt};
use worker_runner::RunnerBody;

/// What the agent says before its first good line: bytes that are not text.
struct Garbled<R>(Option<Vec<u8>>, R);

impl<R: std::io::Read> std::io::Read for Garbled<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if let Some(bytes) = self.0.take() {
            into[..bytes.len()].copy_from_slice(&bytes);
            return Ok(bytes.len());
        }
        self.1.read(into)
    }
}

/// One line that is not UTF-8 is an unknown line: the agent's later lines are read.
#[test]
fn a_garbled_line_does_not_make_the_agent_deaf() {
    let home = TestDir::new("worker-runner-review-g");
    let rt = runtime();
    let (mut process, peer) = scripted_process();
    let original = std::mem::replace(&mut process.stdout, Box::new(std::io::empty()));
    process.stdout = Box::new(Garbled(Some(b"\xff\xfe\n".to_vec()), original));
    let record = Arc::new(Recorder::default());
    let wiring = Wiring {
        record: record.clone(),
        launcher: Arc::new(Handing::the(process)),
        ending: Scripted::named(SCRIPTED_PID, "start-1"),
        surroundings: surroundings(home.path(), agent_env(home.path())),
        moments: common::no_moments(),
        env: Default::default(),
        handle: rt.handle().clone(),
    };
    let body = wiring.body(WorkerAt::Pipes);
    common::started(&body, order(home.path(), WorkerAt::Pipes, "claude")).unwrap();
    peer.say(
        &json!({"type":"system","subtype":"init","session_id":"S1","cwd":"/work","tools":[]})
            .to_string(),
    );
    record.wait("the agent is ready", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentStarted { .. }))
    });
    drop(peer);
}

/// A record that is told the agent's exit and says how it answers: it refuses, or it hangs until it is let go.
struct ExitRecord {
    told: std::sync::Mutex<std::sync::mpsc::Sender<Seen>>,
    hangs: Option<Arc<tokio::sync::Notify>>,
}

impl RunRecord for ExitRecord {
    fn tell(&self, seen: Seen) -> futures::future::BoxFuture<'_, Result<(), RecordError>> {
        let seen_now = seen.clone();
        let _ = self.told.lock().unwrap().send(seen);
        let hangs = self.hangs.clone();
        let is_exit = matches!(seen_now, Seen::AgentExited { .. });
        Box::pin(async move {
            match hangs {
                // Only the exit hangs: the start that was told before it is taken.
                Some(gate) if is_exit => {
                    gate.notified().await;
                    Ok(())
                }
                Some(_) => Ok(()),
                None => Err(RecordError::new("the record is gone")),
            }
        })
    }
}

/// The next fact that `heard` brings, past the start that Claude's adapter has told at its launch (its stream says nothing before it is
/// written to, so the run takes it for started once it runs).
fn exit_told(heard: &std::sync::mpsc::Receiver<Seen>) -> Seen {
    loop {
        let seen = heard.recv_timeout(common::BACKSTOP).unwrap();
        if !matches!(seen, Seen::AgentStarted { .. }) {
            return seen;
        }
    }
}

/// A body whose record is `record`, and the far end of its agent's pipes, which leaves when its input ends.
fn body_telling(
    record: ExitRecord,
) -> (
    (TestDir, tokio::runtime::Runtime),
    RunnerBody,
    std::thread::JoinHandle<()>,
) {
    let home = TestDir::new("worker-runner-exit-record");
    let rt = runtime();
    let (process, mut peer) = scripted_process();
    let wiring = Wiring {
        record: Arc::new(Recorder::default()),
        launcher: Arc::new(Handing::the(process)),
        ending: Scripted::named(SCRIPTED_PID, "start-1"),
        surroundings: surroundings(home.path(), agent_env(home.path())),
        moments: common::no_moments(),
        env: Default::default(),
        handle: rt.handle().clone(),
    };
    let mut equipment = wiring.equipment();
    equipment.record = Arc::new(record);
    let body = RunnerBody::new(equipment, WorkerAt::Pipes);
    common::started(&body, order(home.path(), WorkerAt::Pipes, "claude")).unwrap();
    let ender = std::thread::spawn(move || {
        while peer.heard().is_some() {}
        peer.exit(engine_ports::Exit {
            code: Some(0),
            signal: None,
        });
    });
    ((home, rt), body, ender)
}

/// A record that hangs on the agent's exit does not hold a stop: the exit is the process's, and the stop waits for that.
#[test]
fn a_record_that_hangs_on_the_exit_does_not_hold_a_stop() {
    let (told, heard) = std::sync::mpsc::channel();
    let gate = Arc::new(tokio::sync::Notify::new());
    let (_keep, body, ender) = body_telling(ExitRecord {
        told: std::sync::Mutex::new(told),
        hangs: Some(Arc::clone(&gate)),
    });
    let body = Arc::new(body);
    let (done, stopped) = std::sync::mpsc::channel();
    {
        let body = Arc::clone(&body);
        std::thread::spawn(move || {
            // A grace far longer than the test's backstop: a stop that waited the grace out would not come back in time.
            body.stop(std::time::Duration::from_secs(600));
            let _ = done.send(());
        });
    }
    let result = stopped.recv_timeout(common::BACKSTOP);
    // Let the record go, so that nothing of the test outlives it.
    gate.notify_one();
    result.expect("the stop came back while the record hung on the exit");
    ender.join().unwrap();
    assert!(matches!(exit_told(&heard), Seen::AgentExited { .. }));
}

/// A stop comes back with the end on record: whoever stopped the agent may end this program next.
#[test]
fn a_stop_comes_back_after_the_record_has_the_exit() {
    let (told, heard) = std::sync::mpsc::channel();
    let gate = Arc::new(tokio::sync::Notify::new());
    let (_keep, body, ender) = body_telling(ExitRecord {
        told: std::sync::Mutex::new(told),
        hangs: Some(Arc::clone(&gate)),
    });
    let (done, stopped) = std::sync::mpsc::channel();
    let stopper = std::thread::spawn(move || {
        body.stop(std::time::Duration::from_secs(600));
        let _ = done.send(());
    });
    // The process is over and joined, and the record has not answered yet.
    ender.join().unwrap();
    assert!(stopped.try_recv().is_err(), "the end is not on record yet");
    gate.notify_one();
    stopped
        .recv_timeout(common::BACKSTOP)
        .expect("the stop came back once the record had the end");
    stopper.join().unwrap();
    assert!(matches!(exit_told(&heard), Seen::AgentExited { .. }));
}
