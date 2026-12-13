//! The hand-over policies: a session's unhanded messages become turns on its
//! run, and a turn's end tells the session to hand over what it still holds.

use angzarr_embedded::Payload as _;
use runs::{
    QueueClear, QueueTurn, RunCommand, RunEvent, TurnCompletedRecorded, TurnFailedRecorded,
    TurnInterrupted,
};
use sessions::{Delivery, PendingHanded, SessionRef, UnhandedMessage};

use crate::message_turn::tests::{session_text, World};

const SESSION: &str = "07070707-0707-0707-0707-070707070707";

fn held(id: &str, delivery: Delivery, sender: Option<&str>) -> UnhandedMessage {
    UnhandedMessage {
        message_id: id.to_string(),
        delivery,
        sender: sender.map(|session| SessionRef {
            project_id: "calm-otter".to_string(),
            session: session.to_string(),
        }),
    }
}

fn handed(engine: &str, messages: Vec<UnhandedMessage>) -> PendingHanded {
    PendingHanded {
        run: 2,
        engine: engine.to_string(),
        messages,
    }
}

/// A hand-over owes one turn per message, in the order held, each with its own
/// delivery and sender.
#[test]
fn test_a_hand_over_owes_one_turn_per_message_in_order() {
    let commands = super::turns_for(
        &handed(
            "claude-code",
            vec![
                held("m1", Delivery::Wake, None),
                held("m2", Delivery::Urgent, Some("owner")),
            ],
        ),
        SESSION,
    )
    .expect("a hosted engine's hand-over owes turns");
    let turns: Vec<QueueTurn> = commands
        .orders()
        .iter()
        .map(|(_, any)| match RunCommand::from_any(any).unwrap() {
            RunCommand::QueueTurn(turn) => turn,
            other => panic!("not a turn: {other:?}"),
        })
        .collect();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].message_ids, ["m1"]);
    assert_eq!(turns[1].message_ids, ["m2"]);
    assert_eq!(turns[1].delivery, runs::TurnDelivery::Urgent);
    assert_eq!(turns[1].requester.as_ref().unwrap().session, "owner");
}

/// An engine no runner hosts is delivered by the daemon loop, so its
/// hand-over owes no turn; nor does a hand-over of nothing.
#[test]
fn test_a_hand_over_owes_nothing_for_an_unhosted_engine_or_no_messages() {
    let one = vec![held("m1", Delivery::Wake, None)];
    assert!(super::turns_for(&handed("opencode", one), SESSION).is_none());
    assert!(super::turns_for(&handed("claude-code", Vec::new()), SESSION).is_none());
}

fn completed(session: &str, engine: &str) -> RunEvent {
    RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
        turn: 1,
        session: session.to_string(),
        engine: engine.to_string(),
        ..Default::default()
    })
}

/// Each way a turn ends on a hosted run tells its session; any other event,
/// an engine no runner hosts and a run naming no session tell nothing.
#[test]
fn test_a_turn_end_tells_the_session_only_for_a_hosted_run() {
    let id = session_text();
    assert!(super::told(&completed(&id, "claude-code")).is_some());
    assert!(
        super::told(&RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            turn: 1,
            class: runs::TurnFailureClass::EngineError,
            detail: String::new(),
            message_ids: Vec::new(),
            session: id.clone(),
            owner: None,
            harp: String::new(),
            engine: "claude-code".to_string(),
            incarnation: 0,
        }))
        .is_some()
    );
    assert!(super::told(&RunEvent::TurnInterrupted(TurnInterrupted {
        session: id.clone(),
        engine: "claude-code".to_string(),
        ..Default::default()
    }))
    .is_some());
    assert!(super::told(&completed(&id, "opencode")).is_none());
    assert!(super::told(&completed("", "claude-code")).is_none());
}

/// End to end: a wake to an idle driven child owes its next incarnation and
/// hands the message over in the same decision; the owed run takes its turn once it is enqueued.
#[test]
fn test_a_wake_to_an_idle_child_queues_its_turn_on_the_owed_run() {
    let mut world = World::new();
    world.mint(Some("owner-session"));
    world.end_incarnation();
    world.send("m1");
    assert!(world.turns(2).is_empty(), "no run to take it yet");
    world.enqueue_incarnation(2);
    let turns = world.turns(2);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
}

/// A run's enqueue tells its session too, for a hosted engine only: it is the first moment the
/// run can take what the session holds.
#[test]
fn test_a_run_enqueued_tells_the_session_to_hand_over() {
    let enqueued = |engine: &str| {
        RunEvent::RunEnqueued(runs::RunEnqueued {
            face: None,
            session: session_text(),
            incarnation: 1,
            mode: runs::RunMode::Structured,
            grant: None,
            spec: None,
            harp: String::new(),
            owner: None,
            engine: engine.to_string(),
            location: None,
        })
    };
    assert!(super::told(&enqueued("claude-code")).is_some());
    assert!(super::told(&enqueued("opencode")).is_none());
}

/// End to end: a message sent before its run is enqueued queues no turn (the run refuses it
/// `NoRun`, the session holds it), and the run's enqueue hands it over, so the turn is queued
/// after the enqueue, never before.
#[test]
fn test_a_message_sent_before_the_run_is_enqueued_is_queued_when_it_is() {
    let mut world = World::new();
    world.mint(None);
    world.send("m1");
    assert!(world.run_events(1).is_empty(), "{:?}", world.run_events(1));
    world.enqueue_run();
    let turns = world.turns(1);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
    let events = world.run_events(1);
    assert!(
        matches!(events[0], RunEvent::RunEnqueued(_)),
        "the enqueue comes first: {events:?}"
    );
}

fn clear_due(engine: &str, ids: &[&str]) -> sessions::ClearsDue {
    sessions::ClearsDue {
        run: 1,
        engine: engine.to_string(),
        clear_ids: ids.iter().map(ToString::to_string).collect(),
    }
}

/// A clear owed a runner-hosted engine owes one `QueueClear` per clear on its run, in order; an
/// engine no runner hosts owes none.
#[test]
fn test_a_clear_due_owes_one_queue_clear_per_clear_for_a_hosted_engine_only() {
    let commands = super::clears_for(&clear_due("claude-code", &["c1", "c2"]), SESSION)
        .expect("a hosted engine's clears are queued");
    let clears: Vec<QueueClear> = commands
        .orders()
        .iter()
        .map(|(_, any)| match RunCommand::from_any(any).unwrap() {
            RunCommand::QueueClear(clear) => clear,
            other => panic!("not a clear: {other:?}"),
        })
        .collect();
    assert_eq!(
        clears
            .iter()
            .map(|c| c.clear_id.as_str())
            .collect::<Vec<_>>(),
        ["c1", "c2"]
    );
    assert!(super::clears_for(&clear_due("opencode", &["c1"]), SESSION).is_none());
}

/// End to end: a clear asked of a child whose run is not enqueued yet is refused by the run and
/// recorded refused; once the run is enqueued the session hands it again and the run queues it,
/// before the message sent behind it, which is handed only once the clear is.
#[test]
fn test_a_clear_is_queued_on_the_run_before_the_message_behind_it() {
    let mut world = World::new();
    world.mint(Some("owner-session"));
    world.clear("c1");
    assert!(world.run_events(1).is_empty(), "no run enqueued yet");
    world.enqueue_run();
    let events = world.run_events(1);
    assert!(
        matches!(&events[..], [RunEvent::RunEnqueued(_), RunEvent::ClearQueued(c)] if c.clear_id == "c1"),
        "{events:?}"
    );
    world.send("m1");
    assert!(world.turns(1).is_empty(), "held behind the clear");
    world.clear_handed("c1");
    let events = world.run_events(1);
    assert!(
        matches!(&events[..], [_, RunEvent::ClearQueued(_), RunEvent::TurnQueued(t)] if t.message_ids == ["m1"]),
        "the turn after the clear: {events:?}"
    );
}

/// What a run gives up is told to its session as a refused turn, one per message, keeping the
/// delivery and the sender it came with, so it is held as a new delivery.
#[test]
fn test_what_a_run_gives_up_is_held_by_its_session_with_its_delivery_and_sender() {
    let gave = runs::FeedGaveUp {
        turn: 3,
        message_ids: vec!["m1".to_string()],
        session: session_text(),
        messages: vec![runs::OwedMessage {
            message_id: "m1".to_string(),
            delivery: runs::TurnDelivery::Urgent,
            requester: Some(runs::Requester {
                project_id: "p".to_string(),
                session: "parent".to_string(),
            }),
        }],
    };
    let commands = super::handed_back(&gave, "run-1").expect("a session to tell");
    assert_eq!(commands.orders().len(), 1);
    assert!(super::handed_back(
        &runs::FeedGaveUp {
            session: "no".to_string(),
            ..gave
        },
        "run-1"
    )
    .is_none());
}
