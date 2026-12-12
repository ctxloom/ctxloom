//! The hand-over policies: a session's unhanded messages become turns on its
//! run, and a turn's end tells the session to hand over what it still holds.

use angzarr_embedded::Payload as _;
use runs::{
    QueueTurn, RunCommand, RunEvent, TurnCompletedRecorded, TurnFailedRecorded, TurnInterrupted,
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
/// hands the message over in the same decision, so the new run holds its turn.
#[test]
fn test_a_wake_to_an_idle_child_queues_its_turn_on_the_owed_run() {
    let mut world = World::new();
    world.mint(Some("owner-session"));
    world.end_incarnation();
    world.send("m1");
    let turns = world.turns(2);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
}
