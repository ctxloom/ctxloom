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
use seat_runner::{program_id, HAND_OVER_AFTER_WRITE};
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
