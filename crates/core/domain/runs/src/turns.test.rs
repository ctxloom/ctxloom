//! The turn gate keyed by message ids (D28 S-b). NEW-DESIGN, each test naming
//! the decision it holds. A race (a steer arriving while the turn it steers
//! ends) is forced by calling the transitions in the race's order.

use crate::aggregate::tests::Run;
use crate::{
    InterruptRequested, MessagesJoined, QueueTurn, RecordTurnCompleted, RecordTurnCut,
    RecordTurnFailed, RecordTurnStarted, RequestStop, Requester, RunEvent, TurnDelivery,
    TurnFailureClass, TurnInterrupted, TurnQueued,
};

fn queue(ids: &[&str], delivery: TurnDelivery) -> QueueTurn {
    QueueTurn {
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery,
        requester: None,
    }
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
}

fn completed(turn: u64, of: &[&str]) -> RecordTurnCompleted {
    RecordTurnCompleted {
        turn,
        native_key: String::new(),
        exit_code: 0,
        message_ids: ids(of),
        answer: String::new(),
    }
}

// S-b: a turn carries its messages, and its event says so.
#[test]
fn a_turn_queued_carries_its_messages_and_their_delivery() {
    let mut run = Run::enqueued();
    let events = run
        .command(queue(&["m1", "m2"], TurnDelivery::Wake))
        .unwrap();
    assert_eq!(
        events,
        vec![RunEvent::TurnQueued(TurnQueued {
            prompt_ref: String::new(),
            resume: true,
            message_ids: ids(&["m1", "m2"]),
            delivery: TurnDelivery::Wake,
        })]
    );
    assert_eq!(run.state().turn_in_flight, Some(1));
}

// An interrupt while a turn is in flight is queued and asks the turn in
// flight to be cut, in one decision, naming whose message asked.
#[test]
fn an_interrupt_while_a_turn_is_in_flight_cuts_it_and_is_queued() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let asking = Some(Requester {
        project_id: "p".to_string(),
        session: "owner".to_string(),
    });
    let events = run
        .command(QueueTurn {
            requester: asking.clone(),
            ..queue(&["m2"], TurnDelivery::Interrupt)
        })
        .unwrap();
    assert_eq!(
        events,
        vec![
            RunEvent::InterruptRequested(InterruptRequested {
                turn: 1,
                message_ids: ids(&["m1"]),
                requester: asking,
            }),
            RunEvent::TurnQueued(TurnQueued {
                prompt_ref: String::new(),
                resume: true,
                message_ids: ids(&["m2"]),
                delivery: TurnDelivery::Interrupt,
            }),
        ]
    );
    // The cut turn is still the one in flight until it ends.
    assert_eq!(run.state().turn_in_flight, Some(1));
}

// An urgent cuts the turn at its next point: the run records it as the cut
// it is, with the same request and the next turn, as an interrupt does.
#[test]
fn an_urgent_while_a_turn_is_in_flight_asks_the_cut_and_is_queued() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Urgent)).unwrap();
    assert!(
        matches!(
            events.as_slice(),
            [RunEvent::InterruptRequested(_), RunEvent::TurnQueued(q)]
                if q.delivery == TurnDelivery::Urgent
        ),
        "{events:?}"
    );
}

// A steer joins the turn in flight: it is not queued, asks no cut, and the
// turn holds its message until an end names it.
#[test]
fn a_steer_while_a_turn_is_in_flight_joins_it_and_cuts_nothing() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Steer)).unwrap();
    assert_eq!(
        events,
        vec![RunEvent::MessagesJoined(MessagesJoined {
            turn: 1,
            message_ids: ids(&["m2"]),
        })]
    );
    let state = run.state();
    assert_eq!(state.turns.len(), 1);
    assert_eq!(state.turns[0].message_ids, ids(&["m1"]));
    assert_eq!(state.turns[0].joined, ids(&["m2"]));
    assert!(!state.turns[0].interrupt_requested);
    // An end naming the joined message ends the turn it joined.
    run.fact(completed(0, &["m1", "m2"]), "turn:r:m1:completed");
    assert_eq!(run.state().turn_in_flight, None);
}

// One cut per turn in flight; a later interrupt queues behind the first.
#[test]
fn a_second_interrupt_asks_no_second_cut() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap();
    let events = run
        .command(queue(&["m3"], TurnDelivery::Interrupt))
        .unwrap();
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnQueued(q)] if q.message_ids == ids(&["m3"])),
        "{events:?}"
    );
}

// A wake waits while a turn is in flight, or while a cut is queued behind it.
#[test]
fn a_wake_while_a_turn_is_in_flight_is_refused() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let (code, args) = run.command(queue(&["m9"], TurnDelivery::Wake)).unwrap_err();
    assert_eq!(code, "runs-turn-in-flight");
    assert_eq!(args["turn"], "1");
}

// S-b: a steer to an idle run is a turn like any other: nothing to interrupt.
#[test]
fn a_steer_interrupt_or_urgent_to_an_idle_run_is_queued_with_no_cut() {
    for delivery in [
        TurnDelivery::Steer,
        TurnDelivery::Interrupt,
        TurnDelivery::Urgent,
    ] {
        let mut run = Run::enqueued();
        let events = run.command(queue(&["m1"], delivery)).unwrap();
        assert!(matches!(events.as_slice(), [RunEvent::TurnQueued(_)]));
    }
}

// S-b, the race: the interrupted turn's end hands the gate to the interrupt
// queued behind it, and a wake still waits; the steer's own end frees it.
#[test]
fn the_cut_turns_end_hands_the_gate_to_the_interrupt() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap(); // seq 2, 3
    run.fact(
        RecordTurnFailed {
            turn: 1,
            class: TurnFailureClass::Interrupted,
            detail: String::new(),
            message_ids: ids(&["m1"]),
        },
        "turn:r:m1:failed",
    );
    assert_eq!(run.state().turn_in_flight, Some(3));
    let (code, args) = run.command(queue(&["m4"], TurnDelivery::Wake)).unwrap_err();
    assert_eq!(
        (code.as_str(), args["turn"].as_str()),
        ("runs-turn-in-flight", "3")
    );
    run.fact(completed(3, &["m2"]), "turn:r:m2:completed");
    assert_eq!(run.state().turn_in_flight, None);
    assert!(run.command(queue(&["m4"], TurnDelivery::Wake)).is_ok());
}

// S-b: a turn's end is matched by its messages, whatever number it carries
// (the driver knows the message ids, not the stream's sequence).
#[test]
fn a_turn_ends_by_its_message_ids() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1", "m2"], TurnDelivery::Wake))
        .unwrap();
    run.fact(completed(0, &["m1", "m2"]), "turn:r:m1:completed");
    assert_eq!(run.state().turn_in_flight, None);
}

// S-b: an end naming messages of no open turn frees nothing.
#[test]
fn an_end_naming_no_open_turn_frees_nothing() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.fact(completed(1, &["other"]), "turn:r:other:completed");
    assert_eq!(run.state().turn_in_flight, Some(1));
}

// M1's one-shot path is kept: a turn the run never queued (the launcher's
// own turn 1) records its facts and leaves the gate as it was.
#[test]
fn a_turn_the_run_never_queued_records_its_facts_and_frees_nothing() {
    let mut run = Run::enqueued();
    let started = run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: Vec::new(),
        },
        "turn:r:1:started",
    );
    assert_eq!(started.len(), 1);
    let ended = run.fact(completed(1, &[]), "turn:r:1:completed");
    assert_eq!(ended.len(), 1);
    assert_eq!(run.state().turn_in_flight, None);
    assert!(run.command(queue(&["m1"], TurnDelivery::Wake)).is_ok());
}

// S-a: a turn's start is confirmed by its messages (claude's isReplay echo),
// recorded with them.
#[test]
fn a_turn_started_records_its_messages() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: ids(&["m1"]),
        },
        "turn:r:m1:started",
    );
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnStartedRecorded(s)] if s.message_ids == ids(&["m1"]))
    );
}

// The open turns survive a restart: the gate is folded from the stream.
#[test]
fn the_gate_is_rebuilt_from_the_stream() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap();
    let state = run.state();
    assert_eq!(state.turns.len(), 2);
    assert!(state.turns[0].interrupt_requested);
    assert_eq!(state.turns[1].message_ids, ids(&["m2"]));
}

// P3 (owner ruling 2026-11-25): the turn's ANSWER is recorded on the fact and
// the event, so a caller follows the run's stream for it and the distill
// reaction is a policy on it. RED: neither carries the answer yet.
#[test]
fn a_turn_completed_records_its_answer() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        RecordTurnCompleted {
            answer: "the reply".to_string(),
            ..completed(1, &["m1"])
        },
        "turn:r:m1:completed",
    );
    let [RunEvent::TurnCompletedRecorded(done)] = events.as_slice() else {
        panic!("one TurnCompletedRecorded: {events:?}");
    };
    assert_eq!(done.answer, "the reply");
}

// P3: the turn number is the aggregate's to resolve from the messages the
// turn queued, never the runner's own map (a miss there silently dropped the
// fact). A fact that names the messages and a wrong or missing number is
// recorded under the open turn's.
#[test]
fn the_turn_number_is_resolved_from_the_turns_messages() {
    for named in [0, 99] {
        let mut run = Run::enqueued();
        run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
        let events = run.fact(
            completed(named, &["m1"]),
            &format!("turn:r:m1:completed:{named}"),
        );
        let [RunEvent::TurnCompletedRecorded(done)] = events.as_slice() else {
            panic!("one TurnCompletedRecorded: {events:?}");
        };
        assert_eq!(done.turn, 1, "the fact named turn {named}");
        assert_eq!(run.state().turn_in_flight, None);
    }
}

#[test]
fn a_turn_failed_resolves_its_number_the_same_way() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        RecordTurnFailed {
            turn: 0,
            class: TurnFailureClass::RunnerLost,
            detail: String::new(),
            message_ids: ids(&["m1"]),
        },
        "turn:r:m1:failed",
    );
    let [RunEvent::TurnFailedRecorded(failed)] = events.as_slice() else {
        panic!("one TurnFailedRecorded: {events:?}");
    };
    assert_eq!(failed.turn, 1);
}

fn cut(turn: u64, of: &[&str], output: &str) -> RecordTurnCut {
    RecordTurnCut {
        turn,
        message_ids: ids(of),
        output: output.to_string(),
        engine_exited: false,
    }
}

fn owner() -> Option<Requester> {
    Some(Requester {
        project_id: "p".to_string(),
        session: "owner".to_string(),
    })
}

// A cut the run's own record explains (an interrupt asked it) is recorded as
// interrupted, naming who asked and keeping the engine's output in full; it
// is no failure, and it frees the gate for the interrupt queued behind it.
#[test]
fn a_cut_after_an_interrupt_is_recorded_interrupted_by_its_sender_with_the_output() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Interrupt)
    })
    .unwrap(); // seq 2, 3
    let events = run.fact(cut(1, &["m1"], "[Request interrupted by user]"), "cut:m1");
    assert_eq!(
        events,
        vec![RunEvent::TurnInterrupted(TurnInterrupted {
            turn: 1,
            message_ids: ids(&["m1"]),
            requester: owner(),
            cause: "interrupted".to_string(),
            output: "[Request interrupted by user]".to_string(),
        })]
    );
    assert_eq!(run.state().turn_in_flight, Some(3));
}

// A cut after the run was asked to stop is the stop's: its cause and
// requester are the request's.
#[test]
fn a_cut_after_a_stop_is_recorded_with_the_stops_cause_and_requester() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(RequestStop {
        reason: "close".to_string(),
        requester: owner(),
        cause: "closed".to_string(),
    })
    .unwrap();
    let events = run.fact(cut(1, &["m1"], ""), "cut:m1");
    assert_eq!(
        events,
        vec![RunEvent::TurnInterrupted(TurnInterrupted {
            turn: 1,
            message_ids: ids(&["m1"]),
            requester: owner(),
            cause: "closed".to_string(),
            output: String::new(),
        })]
    );
    assert_eq!(run.state().turn_in_flight, None);
}

// A stop that names no cause is the stop verb's: `stopped`, by the user.
#[test]
fn a_stop_without_a_cause_cuts_as_stopped() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(RequestStop {
        reason: "SIGTERM".to_string(),
        requester: None,
        cause: String::new(),
    })
    .unwrap();
    let events = run.fact(cut(1, &["m1"], ""), "cut:m1");
    assert!(
        matches!(&events[..], [RunEvent::TurnInterrupted(t)] if t.cause == "stopped" && t.requester.is_none()),
        "{events:?}"
    );
}

// A cut nobody asked for is a real failure: told, never hidden as an
// interruption.
#[test]
fn a_cut_nobody_asked_for_is_an_engine_failure() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(cut(1, &["m1"], "partial"), "cut:m1");
    assert!(
        matches!(&events[..], [RunEvent::TurnFailedRecorded(f)]
            if f.class == TurnFailureClass::EngineError && f.turn == 1),
        "{events:?}"
    );
    assert_eq!(run.state().turn_in_flight, None);
}

// A cut naming the turn by its messages alone (the driver knows no sequence)
// is matched to the turn they queued.
#[test]
fn a_cut_names_its_turn_by_its_messages() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Interrupt)
    })
    .unwrap();
    let events = run.fact(cut(0, &["m1"], ""), "cut:m1");
    assert!(
        matches!(&events[..], [RunEvent::TurnInterrupted(t)] if t.turn == 1),
        "{events:?}"
    );
}

// The engine's process ending before it answered the stop it was asked for
// is the close, stop or interrupt it was: recorded interrupted, never failed.
#[test]
fn an_engine_that_exits_before_answering_a_stop_is_interrupted_not_failed() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(RequestStop {
        reason: "close".to_string(),
        requester: owner(),
        cause: "closed".to_string(),
    })
    .unwrap();
    let events = run.fact(
        RecordTurnCut {
            engine_exited: true,
            ..cut(1, &["m1"], "the engine exited mid-turn: ")
        },
        "cut:m1",
    );
    assert!(
        matches!(&events[..], [RunEvent::TurnInterrupted(t)] if t.cause == "closed"),
        "{events:?}"
    );
}

// An engine that exits with nobody having asked it to stop is a failure,
// told with the engine's own words about its exit.
#[test]
fn an_engine_that_exits_unasked_fails_the_turn_with_its_exit_words() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        RecordTurnCut {
            engine_exited: true,
            ..cut(1, &["m1"], "the engine exited mid-turn: killed")
        },
        "cut:m1",
    );
    assert!(
        matches!(&events[..], [RunEvent::TurnFailedRecorded(f)]
            if f.class == TurnFailureClass::EngineError
                && f.detail == "the engine exited mid-turn: killed"),
        "{events:?}"
    );
}

// D21-D: the run's stream keeps the answer TEXT and carries no `answer_ref`
// (field 3 is reserved). A stored event written while the field existed still
// decodes, yields its answer, and drops the old field on the way through.
#[test]
fn a_stored_turn_completed_with_the_retired_answer_ref_still_decodes_to_its_answer() {
    use prost::Message as _;
    // Field 3 (`answer_ref`, retired) = "ref"; field 6 (`answer`) = "hi".
    let stored: &[u8] = &[0x1a, 3, b'r', b'e', b'f', 0x32, 2, b'h', b'i'];
    let event = runs_proto::v1::TurnCompletedRecorded::decode(stored).unwrap();
    assert_eq!(event.answer, "hi");
    assert_eq!(
        event.encode_to_vec(),
        vec![0x32, 2, b'h', b'i'],
        "the retired field 3 must not be re-encoded"
    );
}
