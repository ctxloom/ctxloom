//! The turn gate keyed by message ids. A race (a steer arriving while the turn
//! it steers ends) is forced by calling the transitions in the race's order.

use crate::aggregate::tests::Run;
use crate::{
    EnqueueRun, Face, InterruptObserved, QueueTurn, RecordInterruptObserved, RecordRunExited,
    RecordTurnConcluded, RecordTurnConcludedCompleted, RecordTurnConcludedCut,
    RecordTurnConcludedFailed, RecordTurnConcludedOutcome, RecordTurnFed, RecordTurnStarted,
    RequestStop, Requester, RunEvent, TurnConcludedOutcome, TurnDelivery, TurnFailureClass,
    TurnQueued,
};

fn queue(ids: &[&str], delivery: TurnDelivery) -> QueueTurn {
    QueueTurn {
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery,
        requester: None,
        session: String::new(),
        retry: false,
    }
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
}

/// The fact that the turn `turn` of messages `of` concluded with `outcome`.
fn concluding(turn: u64, of: &[&str], outcome: RecordTurnConcludedOutcome) -> RecordTurnConcluded {
    RecordTurnConcluded {
        turn,
        message_ids: ids(of),
        outcome,
    }
}

fn completed_with(turn: u64, of: &[&str], native_key: &str, answer: &str) -> RecordTurnConcluded {
    concluding(
        turn,
        of,
        RecordTurnConcludedOutcome::Completed(RecordTurnConcludedCompleted {
            native_key: native_key.to_string(),
            answer: answer.to_string(),
        }),
    )
}

fn completed(turn: u64, of: &[&str]) -> RecordTurnConcluded {
    completed_with(turn, of, "", "")
}

fn failed(turn: u64, of: &[&str], class: TurnFailureClass, detail: &str) -> RecordTurnConcluded {
    concluding(
        turn,
        of,
        RecordTurnConcludedOutcome::Failed(RecordTurnConcludedFailed {
            class,
            detail: detail.to_string(),
        }),
    )
}

/// The events' one `TurnConcluded`, panicking when they are not exactly that.
fn the_conclusion(events: &[RunEvent]) -> &crate::TurnConcluded {
    let [RunEvent::TurnConcluded(concluded)] = events else {
        panic!("one TurnConcluded: {events:?}");
    };
    concluded
}

/// The interruption a conclusion records, panicking when it is another outcome.
fn the_interruption(events: &[RunEvent]) -> &crate::TurnConcludedInterrupted {
    match &the_conclusion(events).outcome {
        TurnConcludedOutcome::Interrupted(cut) => cut,
        other => panic!("interrupted: {other:?}"),
    }
}

/// The failure a conclusion records, panicking when it is another outcome.
fn the_failure(events: &[RunEvent]) -> &crate::TurnConcludedFailed {
    match &the_conclusion(events).outcome {
        TurnConcludedOutcome::Failed(failed) => failed,
        other => panic!("failed: {other:?}"),
    }
}

/// A queued turn records its message ids and delivery, and becomes the turn in flight.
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
            session: String::new(),
            requester: None,
            retry: false,
        })]
    );
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// Every hand is one `TurnQueued` carrying its kind, whatever the turn in flight and whatever the
/// kind: the run does not predict what the engine does with it. An interrupt behind an open turn
/// queues as a turn of its own, naming whose message it is, and asks nothing of the stream.
#[test]
fn an_interrupt_while_a_turn_is_in_flight_is_queued_as_a_turn_and_nothing_else() {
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
        vec![RunEvent::TurnQueued(TurnQueued {
            prompt_ref: String::new(),
            resume: true,
            message_ids: ids(&["m2"]),
            delivery: TurnDelivery::Interrupt,
            session: String::new(),
            requester: asking,
            retry: false,
        })]
    );
    // The cut turn is still the one in flight until it ends.
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// An urgent delivery is queued the same as an interrupt: one `TurnQueued`.
#[test]
fn an_urgent_while_a_turn_is_in_flight_is_queued_as_a_turn_and_nothing_else() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Urgent)).unwrap();
    assert!(
        matches!(
            events.as_slice(),
            [RunEvent::TurnQueued(q)] if q.delivery == TurnDelivery::Urgent
        ),
        "{events:?}"
    );
}

/// claude ends a turn an urgent reaches (`aborted_*`, no error): the run records that cut as
/// interrupted by the urgent's sender, never as a failed turn.
#[test]
fn an_urgent_that_ends_the_turn_in_flight_is_recorded_interrupted_by_its_sender() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Urgent)
    })
    .unwrap();
    let events = run.fact(cut(1, &["m1"], ""), "cut:urgent");
    let cut = the_interruption(&events);
    assert_eq!(
        (
            the_conclusion(&events).turn,
            cut.cause.as_str(),
            &cut.requester
        ),
        (1, "interrupted", &owner())
    );
}

/// A steer behind an open turn is queued as a turn of its own, as every hand is: whether it rode
/// the turn in flight is the engine's to say, and it says it by the end that names the steer's
/// message. Such an end ends the steer's turn along with the turn it rode.
#[test]
fn a_steer_while_a_turn_is_in_flight_is_queued_and_an_end_naming_it_ends_its_turn_too() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Steer)).unwrap();
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnQueued(q)]
            if q.message_ids == ids(&["m2"]) && q.delivery == TurnDelivery::Steer),
        "{events:?}"
    );
    assert_eq!(run.state().turns.len(), 2);
    // The engine read the steer inside the turn: its end names both messages.
    run.fact(completed(0, &["m1", "m2"]), "turn:r:m1:concluded");
    assert_eq!(run.state().turn_in_flight, None);
    assert!(run.state().turns.is_empty());
}

/// The turn a steer was meant to join ends before the steer is fed: the steer is the turn in
/// flight then, fed once into the next turn, and the engine's start of it is recorded there.
/// Nothing owes the steer's message again at the run's end.
#[test]
fn a_steer_whose_turn_ended_before_the_feed_is_fed_once_into_the_next_turn() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(queue(&["m2"], TurnDelivery::Steer)).unwrap(); // seq 2
                                                               // The turn ends, naming its own message alone, before the steer was fed.
    run.fact(completed(0, &["m1"]), "turn:r:m1:concluded");
    assert_eq!(run.state().turn_in_flight, Some(2), "the steer is next");
    assert_eq!(
        run.state().unfinished(),
        ids(&["m2"]),
        "never lost: it is still owed while unfed"
    );
    // The feed hands it once; the same hand redelivered is a DUPLICATE.
    let fed = |run: &mut Run| {
        run.is_duplicate(
            RecordTurnFed {
                turn: 2,
                message_ids: ids(&["m2"]),
            },
            "fed:r:2:m2:1",
        )
    };
    assert!(!fed(&mut run), "the first record is applied");
    assert!(fed(&mut run), "a redelivered one is a DUPLICATE");
    assert!(run.state().unfinished().is_empty());
    // The engine starts the next turn on it, and its end ends it.
    run.fact(
        RecordTurnStarted {
            turn: 0,
            message_ids: ids(&["m2"]),
        },
        "turn:r:m2:started",
    );
    assert!(run.state().turns[0].started);
    run.fact(completed(0, &["m2"]), "turn:r:m2:concluded");
    assert_eq!(run.state().turn_in_flight, None);
}

fn observed(turn: u64, of: &[&str]) -> RecordInterruptObserved {
    RecordInterruptObserved {
        turn,
        message_ids: ids(of),
    }
}

fn fed_record(turn: u64, of: &[&str]) -> RecordTurnFed {
    RecordTurnFed {
        turn,
        message_ids: ids(of),
    }
}

fn other() -> Option<Requester> {
    Some(Requester {
        project_id: "p".to_string(),
        session: "other".to_string(),
    })
}

/// The engine reports it took an interrupt as a cut of the turn in flight: the run records that
/// as observed, naming whose message asked it, and it is no merge.
#[test]
fn an_interrupt_the_engine_reports_cutting_is_recorded_observed_with_its_requester() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Interrupt)
    })
    .unwrap(); // seq 2
    run.fact(fed_record(2, &["m2"]), "fed:r:2:m2:1");
    let events = run.fact(observed(2, &["m2"]), "interrupt-observed:r:2:m2");
    assert_eq!(
        events,
        vec![RunEvent::InterruptObserved(InterruptObserved {
            turn: 2,
            message_ids: ids(&["m2"]),
            requester: owner(),
            merged: false,
        })]
    );
}

/// A second interrupt the engine reports cutting, while an earlier one it was handed is still
/// pending behind the turn in flight, is observed as merged into it, naming its own sender: the
/// engine asks no second cut, and the sender is told so.
#[test]
fn an_interrupt_merged_into_a_pending_one_is_observed_merged_naming_its_sender() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Interrupt)
    })
    .unwrap(); // seq 2
    run.command(QueueTurn {
        requester: other(),
        ..queue(&["m3"], TurnDelivery::Interrupt)
    })
    .unwrap(); // seq 3
    run.fact(fed_record(2, &["m2"]), "fed:r:2:m2:1");
    let first = run.fact(observed(2, &["m2"]), "interrupt-observed:r:2:m2");
    assert!(
        matches!(first.as_slice(), [RunEvent::InterruptObserved(o)] if !o.merged),
        "{first:?}"
    );
    run.fact(fed_record(3, &["m3"]), "fed:r:3:m3:1");
    let second = run.fact(observed(3, &["m3"]), "interrupt-observed:r:3:m3");
    assert_eq!(
        second,
        vec![RunEvent::InterruptObserved(InterruptObserved {
            turn: 3,
            message_ids: ids(&["m3"]),
            requester: other(),
            merged: true,
        })]
    );
}

/// An urgent behind a handed interrupt merges as well, and an interrupt the engine was not
/// handed (not recorded fed) is no pending cut to merge into.
#[test]
fn only_an_interrupt_the_engine_was_handed_is_a_pending_cut() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap(); // seq 2, never handed
    run.command(QueueTurn {
        requester: other(),
        ..queue(&["m3"], TurnDelivery::Urgent)
    })
    .unwrap(); // seq 3
    run.fact(fed_record(3, &["m3"]), "fed:r:3:m3:1");
    let events = run.fact(observed(3, &["m3"]), "interrupt-observed:r:3:m3");
    assert!(
        matches!(events.as_slice(), [RunEvent::InterruptObserved(o)] if !o.merged),
        "{events:?}"
    );
}

/// The same observation delivered again (a runner that re-sends, a resumed stream) is a
/// DUPLICATE and records nothing more.
#[test]
fn a_redelivered_interrupt_observation_is_a_duplicate() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap();
    run.fact(observed(2, &["m2"]), "interrupt-observed:r:2:m2");
    assert!(run.is_duplicate(observed(2, &["m2"]), "interrupt-observed:r:2:m2"));
}

/// Hands behind an open turn stay in the order they were handed, whatever their kinds.
#[test]
fn hands_of_every_kind_queue_oldest_first() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    for (id, delivery) in [
        ("m2", TurnDelivery::Steer),
        ("m3", TurnDelivery::Interrupt),
        ("m4", TurnDelivery::Wake),
        ("m5", TurnDelivery::Urgent),
    ] {
        let events = run.command(queue(&[id], delivery)).unwrap();
        assert!(matches!(events.as_slice(), [RunEvent::TurnQueued(_)]));
    }
    let queued: Vec<(Vec<String>, TurnDelivery)> = run
        .state()
        .turns
        .iter()
        .map(|open| (open.message_ids.clone(), open.delivery))
        .collect();
    assert_eq!(
        queued,
        vec![
            (ids(&["m1"]), TurnDelivery::Wake),
            (ids(&["m2"]), TurnDelivery::Steer),
            (ids(&["m3"]), TurnDelivery::Interrupt),
            (ids(&["m4"]), TurnDelivery::Wake),
            (ids(&["m5"]), TurnDelivery::Urgent),
        ]
    );
}

/// A second interrupt behind a turn is queued as a turn too: the run asks no cut of its own,
/// so it has none to ask twice.
#[test]
fn a_second_interrupt_is_queued_like_the_first() {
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

/// Wakes handed while a turn is open queue behind it, each once and in order: none is refused
/// (N messages cost N hands, not N^2/2 refusals and re-hands), and the turn in flight stays the
/// oldest.
#[test]
fn n_wakes_queued_during_an_open_turn_are_none_refused_and_stay_in_order() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    for n in 2..=6 {
        let id = format!("m{n}");
        let events = run
            .command(queue(&[id.as_str()], TurnDelivery::Wake))
            .unwrap();
        assert!(
            matches!(events.as_slice(), [RunEvent::TurnQueued(q)] if q.message_ids == ids(&[id.as_str()])),
            "{events:?}"
        );
    }
    let queued: Vec<Vec<String>> = run
        .state()
        .turns
        .iter()
        .map(|open| open.message_ids.clone())
        .collect();
    assert_eq!(
        queued,
        (1..=6).map(|n| vec![format!("m{n}")]).collect::<Vec<_>>()
    );
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// A steer, interrupt or urgent sent to an idle run is queued as an ordinary turn with
/// nothing to cut.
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

/// The cut turn's end hands the gate to the interrupt queued behind it, a wake queues behind
/// it, and the interrupt's own end hands the gate to that wake.
#[test]
fn the_cut_turns_end_hands_the_gate_to_the_interrupt() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap(); // seq 2
    run.fact(
        failed(1, &["m1"], TurnFailureClass::Interrupted, ""),
        "turn:r:m1:concluded",
    );
    assert_eq!(run.state().turn_in_flight, Some(2));
    let events = run.command(queue(&["m4"], TurnDelivery::Wake)).unwrap(); // seq 4
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnQueued(_)]),
        "{events:?}"
    );
    run.fact(completed(2, &["m2"]), "turn:r:m2:concluded");
    assert_eq!(
        run.state().turn_in_flight,
        Some(4),
        "the wake queued at 4 is next"
    );
}

/// A turn ends by its message ids whatever turn number the end carries, because the
/// driver knows messages, not stream sequences.
#[test]
fn a_turn_ends_by_its_message_ids() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1", "m2"], TurnDelivery::Wake))
        .unwrap();
    run.fact(completed(0, &["m1", "m2"]), "turn:r:m1:concluded");
    assert_eq!(run.state().turn_in_flight, None);
}

/// An end that names the messages of no open turn leaves the gate as it was.
#[test]
fn an_end_naming_no_open_turn_frees_nothing() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.fact(completed(1, &["other"]), "turn:r:other:concluded");
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// A turn the run never queued, such as the launcher's own first turn, records its
/// facts and leaves the gate untouched.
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
    let ended = run.fact(completed(1, &[]), "turn:r:1:concluded");
    assert_eq!(ended.len(), 1);
    assert_eq!(run.state().turn_in_flight, None);
    assert!(run.command(queue(&["m1"], TurnDelivery::Wake)).is_ok());
}

/// A turn's start is recorded with the messages that confirmed it.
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

/// The open turns and their kinds are folded from the stream, so the gate
/// survives a restart.
#[test]
fn the_gate_is_rebuilt_from_the_stream() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.command(queue(&["m2"], TurnDelivery::Interrupt))
        .unwrap();
    let state = run.state();
    assert_eq!(state.turns.len(), 2);
    assert_eq!(state.turns[1].delivery, TurnDelivery::Interrupt);
    assert_eq!(state.turns[1].message_ids, ids(&["m2"]));
}

/// A completed turn records its answer on the event, so callers follow the run's stream
/// for it.
#[test]
fn a_turn_completed_records_its_answer() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        completed_with(1, &["m1"], "", "the reply"),
        "turn:r:m1:concluded",
    );
    let TurnConcludedOutcome::Completed(done) = &the_conclusion(&events).outcome else {
        panic!("completed: {events:?}");
    };
    assert_eq!(done.answer, "the reply");
}

/// The aggregate resolves the turn number from the turn's messages, so a fact naming a
/// wrong or missing number is still recorded under the open turn.
#[test]
fn the_turn_number_is_resolved_from_the_turns_messages() {
    for named in [0, 99] {
        let mut run = Run::enqueued();
        run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
        let events = run.fact(
            completed(named, &["m1"]),
            &format!("turn:r:m1:concluded:{named}"),
        );
        let done = the_conclusion(&events);
        assert_eq!(done.turn, 1, "the fact named turn {named}");
        assert_eq!(run.state().turn_in_flight, None);
    }
}

/// A failed turn fact naming no turn number is recorded under the turn its messages
/// queued.
#[test]
fn a_turn_failed_resolves_its_number_the_same_way() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        failed(0, &["m1"], TurnFailureClass::RunnerLost, ""),
        "turn:r:m1:concluded",
    );
    assert_eq!(the_conclusion(&events).turn, 1);
}

fn cut(turn: u64, of: &[&str], output: &str) -> RecordTurnConcluded {
    cut_exited(turn, of, output, false)
}

fn cut_exited(turn: u64, of: &[&str], output: &str, exited: bool) -> RecordTurnConcluded {
    concluding(
        turn,
        of,
        RecordTurnConcludedOutcome::Cut(RecordTurnConcludedCut {
            output: output.to_string(),
            engine_exited: exited,
        }),
    )
}

fn owner() -> Option<Requester> {
    Some(Requester {
        project_id: "p".to_string(),
        session: "owner".to_string(),
    })
}

/// A cut explained by an interrupt is recorded as interrupted, naming who asked and
/// keeping the engine's output, and frees the gate for the queued interrupt.
#[test]
fn a_cut_after_an_interrupt_is_recorded_interrupted_by_its_sender_with_the_output() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap(); // seq 1
    run.command(QueueTurn {
        requester: owner(),
        ..queue(&["m2"], TurnDelivery::Interrupt)
    })
    .unwrap(); // seq 2
    let events = run.fact(cut(1, &["m1"], "[Request interrupted by user]"), "cut:m1");
    assert_eq!(
        events,
        vec![RunEvent::TurnConcluded(crate::TurnConcluded {
            turn: 1,
            message_ids: ids(&["m1"]),
            session: crate::aggregate::tests::SESSION.to_string(),
            owner: None,
            harp: String::new(),
            incarnation: 1,
            outcome: TurnConcludedOutcome::Interrupted(crate::TurnConcludedInterrupted {
                requester: owner(),
                cause: "interrupted".to_string(),
                output: "[Request interrupted by user]".to_string(),
            }),
        })]
    );
    assert_eq!(run.state().turn_in_flight, Some(2));
}

/// A cut after a stop request is recorded with the stop's own cause and requester.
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
        vec![RunEvent::TurnConcluded(crate::TurnConcluded {
            turn: 1,
            message_ids: ids(&["m1"]),
            session: crate::aggregate::tests::SESSION.to_string(),
            owner: None,
            harp: String::new(),
            incarnation: 1,
            outcome: TurnConcludedOutcome::Interrupted(crate::TurnConcludedInterrupted {
                requester: owner(),
                cause: "closed".to_string(),
                output: String::new(),
            }),
        })]
    );
    assert_eq!(run.state().turn_in_flight, None);
}

/// A stop that names no cause cuts the turn with the cause `stopped` and no requester.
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
        {
            let cut = the_interruption(&events);
            cut.cause == "stopped" && cut.requester.is_none()
        },
        "{events:?}"
    );
}

/// A cut nobody asked for is recorded as an engine failure rather than hidden as an
/// interruption.
#[test]
fn a_cut_nobody_asked_for_is_an_engine_failure() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(cut(1, &["m1"], "partial"), "cut:m1");
    assert!(
        the_failure(&events).class == TurnFailureClass::EngineError
            && the_conclusion(&events).turn == 1,
        "{events:?}"
    );
    assert_eq!(run.state().turn_in_flight, None);
}

/// A cut naming its turn only by its messages is matched to the turn they queued.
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
        {
            the_interruption(&events);
            the_conclusion(&events).turn == 1
        },
        "{events:?}"
    );
}

/// An engine that exits before answering a stop it was asked for is recorded as
/// interrupted with the stop's cause, never failed.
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
        cut_exited(1, &["m1"], "the engine exited mid-turn: ", true),
        "cut:m1",
    );
    assert!(the_interruption(&events).cause == "closed", "{events:?}");
}

/// An engine that exits when nobody asked it to stop fails the turn, with the engine's
/// own words about its exit.
#[test]
fn an_engine_that_exits_unasked_fails_the_turn_with_its_exit_words() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.fact(
        cut_exited(1, &["m1"], "the engine exited mid-turn: killed", true),
        "cut:m1",
    );
    assert!(
        {
            let failure = the_failure(&events);
            failure.class == TurnFailureClass::EngineError
                && failure.detail == "the engine exited mid-turn: killed"
        },
        "{events:?}"
    );
}

/// The run enqueued as a terminal's: its turns are observed, not gated.
fn terminal() -> Run {
    let mut run = Run::new();
    run.command(EnqueueRun {
        face: Some(Face::Terminal),
        ..crate::aggregate::tests::enqueue()
    })
    .unwrap();
    run
}

/// A turn queued before the run's enqueue is refused `NoRun`: it records nothing, so the later
/// enqueue still succeeds and holds no turn.
#[test]
fn a_turn_queued_before_the_enqueue_is_refused_and_the_enqueue_still_succeeds() {
    let mut run = Run::new();
    let (code, _) = run
        .command(QueueTurn {
            session: "s1".to_string(),
            ..queue(&["m1"], TurnDelivery::Wake)
        })
        .unwrap_err();
    assert_eq!(code, "runs-no-run");
    run.command(crate::aggregate::tests::enqueue()).unwrap();
    assert!(run.state().turns.is_empty());
}

/// A stop asked before the enqueue is recorded once, and the enqueue after it is
/// refused `stopped-before-enqueue`.
#[test]
fn a_stop_before_the_enqueue_is_recorded_and_refuses_the_enqueue() {
    let mut run = Run::new();
    let stop = || RequestStop {
        reason: "x".to_string(),
        requester: None,
        cause: "closed".to_string(),
    };
    let events = run.command(stop()).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::StopRequested(_)]),
        "{events:?}"
    );
    assert!(
        run.command(stop()).unwrap().is_empty(),
        "a second stop records nothing"
    );
    let (code, _) = run.command(crate::aggregate::tests::enqueue()).unwrap_err();
    assert_eq!(code, "runs-stopped-before-enqueue");
    assert!(run.state().mode.is_none(), "nothing was enqueued");
}

/// The enqueue's face is recorded on the run.
#[test]
fn the_enqueue_records_the_runs_face() {
    assert_eq!(terminal().state().face, Some(Face::Terminal));
    assert_eq!(Run::enqueued().state().face, None);
}

/// On a terminal run a wake while a turn is in flight is queued, not refused: its
/// turns are observed.
#[test]
fn a_wake_on_a_terminal_run_is_queued_while_a_turn_is_in_flight() {
    let mut run = terminal();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Wake)).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::TurnQueued(_)]),
        "{events:?}"
    );
    assert_eq!(run.state().turns.len(), 2);
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// On a driven run a wake while a turn is in flight is queued behind it, as a terminal's is.
#[test]
fn a_wake_on_a_driven_run_is_queued_while_a_turn_is_in_flight() {
    let mut run = Run::new();
    run.command(EnqueueRun {
        face: Some(Face::Driven),
        ..crate::aggregate::tests::enqueue()
    })
    .unwrap();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let events = run.command(queue(&["m2"], TurnDelivery::Wake)).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::TurnQueued(_)]),
        "{events:?}"
    );
    assert_eq!(run.state().turns.len(), 2);
}

/// A turn queued after the run's end is still refused (the end fence).
#[test]
fn a_turn_after_the_end_is_still_refused() {
    let mut run = Run::enqueued();
    run.fact(
        crate::RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit",
    );
    let (code, _) = run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap_err();
    assert_eq!(code, "runs-ended");
}

// ------------------------------------------------- the end, addressed

fn exit() -> RecordRunExited {
    RecordRunExited {
        detail: String::new(),
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    }
}

fn the_end(events: Vec<RunEvent>) -> crate::RunEnded {
    events
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("the run ended")
}

/// The end names the run's session, so a policy addresses the session's own
/// record without reading the run.
#[test]
fn the_end_names_its_session() {
    let mut run = Run::enqueued();
    let ended = the_end(run.fact(exit(), "exit:r"));
    assert_eq!(ended.session, crate::aggregate::tests::SESSION);
}

/// The end carries the cause the run recorded for its stop; a run no stop was
/// asked of carries none.
#[test]
fn the_end_carries_the_stop_cause_the_run_recorded() {
    let mut stopped = Run::enqueued();
    stopped
        .command(RequestStop {
            reason: String::new(),
            requester: None,
            cause: "drained".to_string(),
        })
        .unwrap();
    assert_eq!(
        the_end(stopped.fact(exit(), "exit:r")).stop_cause,
        "drained"
    );

    let mut unasked = Run::enqueued();
    assert_eq!(the_end(unasked.fact(exit(), "exit:r")).stop_cause, "");
}

/// The end says whether a native session was bound: a completed turn that
/// named one binds it, one that named none does not.
#[test]
fn the_end_says_whether_a_native_session_was_bound() {
    let mut bound = Run::enqueued();
    bound.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    bound.fact(
        completed_with(1, &["m1"], "native-1", ""),
        "turn:r:1:concluded",
    );
    assert!(the_end(bound.fact(exit(), "exit:r")).native_bound);

    let mut unbound = Run::enqueued();
    unbound.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    unbound.fact(completed(1, &["m1"]), "turn:r:1:concluded");
    assert!(!the_end(unbound.fact(exit(), "exit:r")).native_bound);
}

/// The end names the run's incarnation, so the session is told which of its
/// incarnations ended without a read of the run.
#[test]
fn the_end_names_its_incarnation() {
    let mut run = Run::enqueued();
    let ended = the_end(run.fact(exit(), "exit:r"));
    assert_eq!(ended.incarnation, run.state().incarnation);
    assert_ne!(ended.incarnation, 0);
}

/// The end lists the messages of the turns queued and never completed,
/// oldest first, with the steers taken into them; a completed turn's are not
/// listed.
#[test]
fn the_end_lists_the_messages_of_turns_never_completed() {
    let mut run = Run::enqueued();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    run.fact(completed(1, &["m1"]), "turn:r:1:concluded");
    run.command(queue(&["m2", "m3"], TurnDelivery::Wake))
        .unwrap();
    assert_eq!(
        the_end(run.fact(exit(), "exit:r")).unfinished,
        ids(&["m2", "m3"])
    );

    let mut clean = Run::enqueued();
    assert!(the_end(clean.fact(exit(), "exit:r")).unfinished.is_empty());
}

/// A turn's start, completion, failure and cut are observations: each is
/// recorded on a run that has already ended, not gated on its liveness.
#[test]
fn a_turn_fact_after_the_end_is_recorded() {
    let mut run = Run::enqueued();
    run.fact(exit(), "exit:r");
    let started = run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: ids(&["m1"]),
        },
        "turn:r:1:started",
    );
    assert!(matches!(
        started.as_slice(),
        [RunEvent::TurnStartedRecorded(_)]
    ));
    let done = run.fact(completed(2, &["m2"]), "turn:r:2:concluded");
    assert!(matches!(done.as_slice(), [RunEvent::TurnConcluded(_)]));
    let failed = run.fact(
        failed(3, &["m3"], TurnFailureClass::EngineError, ""),
        "turn:r:3:concluded",
    );
    assert!(matches!(failed.as_slice(), [RunEvent::TurnConcluded(_)]));
    let cut = run.fact(cut(4, &["m4"], ""), "turn:r:4:concluded");
    assert_eq!(cut.len(), 1);
    assert_eq!(run.state().ended, Some(crate::EndCause::RunnerExit));
}

/// An owned child's run records its owner and harp from the enqueue, and each
/// turn's conclusion (completed, failed, cut) copies them with the session, so a
/// policy can tell the owner without reading the session.
#[test]
fn test_turn_conclusions_carry_the_session_owner_and_harp_of_the_enqueue() {
    let mut run = Run::new();
    run.command(EnqueueRun {
        owner: owner(),
        harp: "amber-swift-owl".to_string(),
        ..crate::aggregate::tests::enqueue()
    })
    .unwrap();
    run.command(queue(&["m1"], TurnDelivery::Wake)).unwrap();
    let concluded = run.fact(completed(1, &["m1"]), "done:m1");
    let done = the_conclusion(&concluded);
    assert_eq!(done.session, crate::aggregate::tests::SESSION);
    assert_eq!(done.owner, owner());
    assert_eq!(done.harp, "amber-swift-owl");

    run.command(queue(&["m2"], TurnDelivery::Wake)).unwrap();
    let ended = run.fact(
        failed(0, &["m2"], TurnFailureClass::EngineError, ""),
        "fail:m2",
    );
    let failure = the_conclusion(&ended);
    assert_eq!(
        (&failure.session[..], &failure.owner, &failure.harp[..]),
        (
            crate::aggregate::tests::SESSION,
            &owner(),
            "amber-swift-owl"
        )
    );

    run.command(queue(&["m3"], TurnDelivery::Wake)).unwrap();
    run.command(RequestStop {
        reason: "close".to_string(),
        requester: None,
        cause: "closed".to_string(),
    })
    .unwrap();
    let events = run.fact(cut(3, &["m3"], ""), "cut:m3");
    the_interruption(&events);
    let cut = the_conclusion(&events);
    assert_eq!(
        (&cut.session[..], &cut.owner, &cut.harp[..]),
        (
            crate::aggregate::tests::SESSION,
            &owner(),
            "amber-swift-owl"
        )
    );
}
