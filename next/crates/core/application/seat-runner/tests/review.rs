//! Review proofs: each test forces an order that the other tests leave to luck. All are ignored: they are red today.
//! Run: `just next-test -p seat-runner --test review --run-ignored all`

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its threads and files are the test's own"
)]

mod common;

use std::sync::Arc;

use common::{agent_env, order, runtime, surroundings, Recorder, Scripted, Wiring};
use engine_ports::{scripted_process, Handing, SCRIPTED_PID};
use seat_ports::{AgentBody, HandOver, MessageId, SeatName, SeatedAt, Seen, Way};
use seat_runner::{program_id, HAND_OVER_AFTER_WRITE, START_BEFORE_LAUNCH};
use seat_test_support::TestMoments;
use serde_json::json;
use test_dir::TestDir;

fn uuid(id: &str) -> String {
    program_id(&SeatName::from("brave-otter"), &MessageId::from(id))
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

fn rig(moments: Arc<dyn seat_ports::Moments>) -> Rig {
    let home = TestDir::new("seat-runner-review");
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

/// A turn that begins and ends between the write and the hand-over's own bookkeeping leaves `turn_running` set for good:
/// the settle sets it after the watcher cleared it, and no later event clears it.
#[test]
#[ignore = "review: body.rs settle() sets turn_running after the turn already ended; every later wake is refused 'a turn runs'"]
fn a_turn_that_ends_before_the_hand_over_settles_does_not_block_wakes_for_ever() {
    let home = TestDir::new("seat-runner-review-m");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(HAND_OVER_AFTER_WRITE.name()).unwrap();
    let mut r = rig(Arc::new(moments.clone()));
    let body = Arc::new(r.wiring.body(SeatedAt::Pipes));
    body.start(order(r.home.path(), SeatedAt::Pipes, "claude"))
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

/// The same with an interrupt: its turn begins before the counter is raised, so the counter stays raised.
#[test]
#[ignore = "review: body.rs settle() raises interrupts_pending after the watcher lowered it (saturating at 0); wakes are refused for good"]
fn an_interrupts_turn_that_begins_before_the_hand_over_settles_does_not_block_wakes_for_ever() {
    let home = TestDir::new("seat-runner-review-i");
    let moments = TestMoments::open(home.path()).unwrap();
    let mut r = rig(Arc::new(moments.clone()));
    let body = Arc::new(r.wiring.body(SeatedAt::Pipes));
    body.start(order(r.home.path(), SeatedAt::Pipes, "claude"))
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

/// One line that is not UTF-8 ends the reader of the agent's output (`child.rs` `lines()` then `break`): the agent runs on,
/// nothing it says is seen again, and nothing drains its pipe.
#[test]
#[ignore = "review: engine-claude child.rs reader breaks on the first non-UTF-8 line; the agent's later lines are never read"]
fn a_garbled_line_does_not_make_the_agent_deaf() {
    let home = TestDir::new("seat-runner-review-g");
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
    let body = wiring.body(SeatedAt::Pipes);
    body.start(order(home.path(), SeatedAt::Pipes, "claude"))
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

/// A refused second start clears the first start's "starting" flag, so a third start is let in beside the first: two agents.
/// (When the fault is fixed the second `wait_held` never returns: the third start is refused at the gate; delete this test then.)
#[test]
#[ignore = "review: body.rs start() error path sets starting=false even for a start that was refused because another is in flight"]
fn a_refused_start_does_not_let_a_third_start_in_beside_the_first() {
    let home = TestDir::new("seat-runner-review-s");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(START_BEFORE_LAUNCH.name()).unwrap();
    let r = rig(Arc::new(moments.clone()));
    let launches = r.wiring.launcher.clone();
    let _ = launches;
    let body = Arc::new(r.wiring.body(SeatedAt::Pipes));
    let first = {
        let (body, order) = (
            Arc::clone(&body),
            order(r.home.path(), SeatedAt::Pipes, "claude"),
        );
        std::thread::spawn(move || body.start(order))
    };
    moments.wait_held(START_BEFORE_LAUNCH.name(), 1).unwrap();
    let second = body.start(order(r.home.path(), SeatedAt::Pipes, "claude"));
    assert!(second.is_err(), "a start is in flight");
    let third = {
        let (body, order) = (
            Arc::clone(&body),
            order(r.home.path(), SeatedAt::Pipes, "claude"),
        );
        std::thread::spawn(move || body.start(order))
    };
    // Held beside the first: it got past the gate.
    moments.wait_held(START_BEFORE_LAUNCH.name(), 2).unwrap();
    moments.release(START_BEFORE_LAUNCH.name()).unwrap();
    let results = [first.join().unwrap(), third.join().unwrap()];
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert_eq!(
        r.record
            .all()
            .iter()
            .filter(|s| matches!(s, Seen::CouldNotStart { .. }))
            .count(),
        1,
        "only the refused second start is told as not started: {:?}",
        r.record.all()
    );
}
