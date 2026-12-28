//! Orders that the other tests leave to luck, each forced by a held moment or a scripted line: a turn that ends before the
//! hand-over has noted its write, an agent's garbled line, a start that is refused while another is in flight, a record that
//! refuses or hangs when it is told the agent's exit.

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
use worker_ports::{
    AgentBody, HandOver, MessageId, RecordError, RunRecord, Seen, Way, WorkerAt, WorkerName,
};
use worker_runner::{program_id, RunnerBody, Trouble, HAND_OVER_AFTER_WRITE, START_BEFORE_LAUNCH};
use worker_test_support::TestMoments;

fn uuid(id: &str) -> String {
    program_id(&WorkerName::from("brave-otter"), &MessageId::from(id))
}

fn hand(id: &str, way: Way) -> HandOver {
    HandOver {
        message: MessageId::from(id),
        text: id.to_string(),
        way,
        retry: false,
    }
}

struct Rig {
    home: TestDir,
    _rt: tokio::runtime::Runtime,
    record: Arc<Recorder>,
    wiring: Wiring,
    peer: Option<engine_ports::Peer>,
}

fn rig(moments: Arc<dyn worker_ports::Moments>) -> Rig {
    let home = TestDir::new("worker-runner-review");
    let rt = runtime();
    let (process, peer) = scripted_process();
    let record = Arc::new(Recorder::default());
    let wiring = Wiring {
        record: record.clone(),
        launcher: Arc::new(Handing::the(process)),
        ending: Scripted::named(SCRIPTED_PID, "start-1"),
        surroundings: surroundings(home.path(), agent_env(home.path())),
        moments,
        env: Default::default(),
        handle: rt.handle().clone(),
    };
    Rig {
        home,
        _rt: rt,
        record,
        wiring,
        peer: Some(peer),
    }
}

fn say_turn(peer: &engine_ports::Peer, id: &str) {
    peer.say(
        &json!({"type":"user","uuid":uuid(id),"isReplay":true,"session_id":"S1",
        "message":{"role":"user","content":"x"}})
        .to_string(),
    );
    peer.say(
        &json!({"type":"result","subtype":"success","is_error":false,"result":"done",
        "session_id":"S1","user_message_uuids":[uuid(id)]})
        .to_string(),
    );
}

fn ended(n: usize) -> impl Fn(&[Seen]) -> bool {
    move |s| {
        s.iter()
            .filter(|x| matches!(x, Seen::TurnEnded { .. }))
            .count()
            >= n
    }
}

/// A turn that begins and ends between the write and the hand-over's own note of it leaves nothing that blocks a wake.
#[test]
fn a_turn_that_ends_before_the_hand_over_settles_does_not_block_wakes_for_ever() {
    let home = TestDir::new("worker-runner-review-m");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(HAND_OVER_AFTER_WRITE.name()).unwrap();
    let mut r = rig(Arc::new(moments.clone()));
    let body = Arc::new(r.wiring.body(WorkerAt::Pipes));
    body.start(order(r.home.path(), WorkerAt::Pipes, "claude"))
        .unwrap();
    let mut peer = r.peer.take().unwrap();
    let giver = {
        let body = Arc::clone(&body);
        std::thread::spawn(move || body.hand_over(hand("m1", Way::Wake)))
    };
    moments.wait_held(HAND_OVER_AFTER_WRITE.name(), 1).unwrap();
    peer.heard().unwrap();
    say_turn(&peer, "m1");
    r.record.wait("the turn ended", ended(1));
    moments.release(HAND_OVER_AFTER_WRITE.name()).unwrap();
    giver.join().unwrap().unwrap();
    let again = body.hand_over(hand("m2", Way::Wake));
    assert!(again.is_ok(), "no turn runs, yet: {again:?}");
}

/// The same with an interrupt: its turn begins and ends before the hand-over has noted the write.
#[test]
fn an_interrupts_turn_that_begins_before_the_hand_over_settles_does_not_block_wakes_for_ever() {
    let home = TestDir::new("worker-runner-review-i");
    let moments = TestMoments::open(home.path()).unwrap();
    let mut r = rig(Arc::new(moments.clone()));
    let body = Arc::new(r.wiring.body(WorkerAt::Pipes));
    body.start(order(r.home.path(), WorkerAt::Pipes, "claude"))
        .unwrap();
    let mut peer = r.peer.take().unwrap();
    body.hand_over(hand("m1", Way::Wake)).unwrap();
    peer.heard().unwrap();
    say_turn(&peer, "m1");
    r.record.wait("first turn ended", ended(1));
    moments.hold(HAND_OVER_AFTER_WRITE.name()).unwrap();
    let giver = {
        let body = Arc::clone(&body);
        std::thread::spawn(move || body.hand_over(hand("m2", Way::Interrupt)))
    };
    moments.wait_held(HAND_OVER_AFTER_WRITE.name(), 1).unwrap();
    peer.heard().unwrap();
    say_turn(&peer, "m2");
    r.record.wait("second turn ended", ended(2));
    moments.release(HAND_OVER_AFTER_WRITE.name()).unwrap();
    giver.join().unwrap().unwrap();
    let again = body.hand_over(hand("m3", Way::Wake));
    assert!(again.is_ok(), "no turn runs, yet: {again:?}");
}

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
    body.start(order(home.path(), WorkerAt::Pipes, "claude"))
        .unwrap();
    peer.say(
        &json!({"type":"system","subtype":"init","session_id":"S1","cwd":"/work","tools":[]})
            .to_string(),
    );
    record.wait("the agent is ready", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentStarted { .. }))
    });
    drop(peer);
}

/// A second start is refused while the first is in flight and changes nothing: a third is refused at the gate as well, and the record is told of no start that did not happen.
#[test]
fn a_refused_start_changes_nothing() {
    let home = TestDir::new("worker-runner-review-s");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(START_BEFORE_LAUNCH.name()).unwrap();
    let r = rig(Arc::new(moments.clone()));
    let body = Arc::new(r.wiring.body(WorkerAt::Pipes));
    let first = {
        let (body, order) = (
            Arc::clone(&body),
            order(r.home.path(), WorkerAt::Pipes, "claude"),
        );
        std::thread::spawn(move || body.start(order))
    };
    moments.wait_held(START_BEFORE_LAUNCH.name(), 1).unwrap();
    // Both come back at once; one that got past the gate would wait at the held moment, and the test says so.
    let (done, answered) = std::sync::mpsc::channel();
    for _ in 0..2 {
        let (body, order, done) = (
            Arc::clone(&body),
            order(r.home.path(), WorkerAt::Pipes, "claude"),
            done.clone(),
        );
        std::thread::spawn(move || done.send(body.start(order)));
    }
    for _ in 0..2 {
        let refused = answered
            .recv_timeout(common::BACKSTOP)
            .expect("a refused start comes back while the first is in flight");
        assert!(refused.is_err(), "a start is in flight");
    }
    moments.release(START_BEFORE_LAUNCH.name()).unwrap();
    first.join().unwrap().unwrap();
    // The agent runs, and a start after it is refused too, saying nothing.
    assert!(body
        .start(order(r.home.path(), WorkerAt::Pipes, "claude"))
        .is_err());
    r.record
        .wait("the agent that runs is told", |s| !s.is_empty());
    assert!(
        matches!(r.record.all().as_slice(), [Seen::AgentStarted { .. }]),
        "nothing is told of a start that did not happen, only of the one that did: {:?}",
        r.record.all()
    );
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
    body.start(order(home.path(), WorkerAt::Pipes, "claude"))
        .unwrap();
    let ender = std::thread::spawn(move || {
        while peer.heard().is_some() {}
        peer.exit(engine_ports::Exit {
            code: Some(0),
            signal: None,
        });
    });
    ((home, rt), body, ender)
}

/// A record that refuses the agent's exit: the caller learns which fact it was, whole, and the stop is not held.
#[test]
fn an_exit_the_record_refused_is_kept_for_the_caller() {
    let (told, heard) = std::sync::mpsc::channel();
    let (_keep, body, ender) = body_telling(ExitRecord {
        told: std::sync::Mutex::new(told),
        hangs: None,
    });
    body.stop(std::time::Duration::from_secs(10));
    ender.join().unwrap();
    let exit = exit_told(&heard);
    assert!(matches!(exit, Seen::AgentExited { code: Some(0), .. }));
    // The refused start comes first, and the exit after it: each is kept whole.
    let mut troubles = Vec::new();
    while !troubles
        .iter()
        .any(|t| matches!(t, Trouble::Record { seen, .. } if *seen == exit))
    {
        let more = body.await_trouble(common::BACKSTOP);
        assert!(!more.is_empty(), "the exit was lost: {troubles:?}");
        troubles.extend(more);
    }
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

/// The thread that waits for troubles ends when told it is done, not when its wait is over.
#[test]
fn the_wait_for_troubles_ends_when_it_is_told_it_is_done() {
    let (told, _heard) = std::sync::mpsc::channel();
    let (_keep, body, _ender) = body_telling(ExitRecord {
        told: std::sync::Mutex::new(told),
        hangs: None,
    });
    let body = Arc::new(body);
    // The record refuses everything it is told, the start among it: that trouble is taken before the wait that the test is about.
    assert_eq!(body.await_trouble(common::BACKSTOP).len(), 1);
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ended, waited) = std::sync::mpsc::channel();
    let waiting = {
        let (body, done) = (Arc::clone(&body), Arc::clone(&done));
        std::thread::spawn(move || {
            let troubles = body.await_trouble_until(common::BACKSTOP, &done);
            let _ = ended.send(troubles.len());
        })
    };
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    body.wake_trouble();
    assert_eq!(
        waited.recv_timeout(std::time::Duration::from_secs(5)),
        Ok(0)
    );
    waiting.join().unwrap();
}
