//! The hand-over policies: a session's unhanded messages become turns on its
//! run, and a run's enqueue tells the session to hand over what it holds.

use crate::testing::{sent, sent_as};
use runs::{QueueClear, QueueTurn, RunCommand, RunEvent};
use sessions::{Delivery, HandedOver, SessionRef, UnhandedMessage};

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
        retry: false,
    }
}

fn handed(engine: &str, messages: Vec<UnhandedMessage>) -> HandedOver {
    HandedOver {
        run: 2,
        engine: engine.to_string(),
        messages,
        clear_ids: Vec::new(),
    }
}

/// A hand-over owes one turn per message, in the order held, each with its own
/// delivery and sender.
#[test]
fn test_a_hand_over_owes_one_turn_per_message_in_order() {
    let commands = super::queued_for(
        &handed(
            "claude-code",
            vec![
                held("m1", Delivery::Wake, None),
                held("m2", Delivery::Urgent, Some("owner")),
            ],
        ),
        SESSION,
    );
    let turns: Vec<QueueTurn> = sent_as::<RunCommand, _>(commands)
        .into_iter()
        .map(|(_, command)| match command {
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

/// A hand-over owes a turn for every engine, opencode included; a hand-over of nothing owes none.
#[test]
fn test_a_hand_over_owes_a_turn_for_opencode_and_nothing_for_no_messages() {
    let one = vec![held("m1", Delivery::Wake, None)];
    assert!(!sent(super::queued_for(&handed("opencode", one), SESSION)).is_empty());
    assert!(sent(super::queued_for(
        &handed("claude-code", Vec::new()),
        SESSION
    ))
    .is_empty());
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

/// A run's enqueue tells its session, naming the incarnation: it is the first moment the run can
/// take what the session holds. A run naming no session tells nothing.
#[test]
fn test_a_run_enqueued_tells_the_session_to_hand_over() {
    let enqueued = |session: String, incarnation: u32| runs::RunEnqueued {
        face: None,
        session,
        incarnation,
        mode: runs::RunMode::Structured,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: "claude-code".to_string(),
        location: None,
    };
    let (_, fact) = super::told(&enqueued(session_text(), 3)).expect("a told session");
    assert_eq!(fact.incarnation, 3);
    assert!(super::told(&enqueued(String::new(), 1)).is_none());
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

/// End to end: what a lost run owed again, the messages of a turn its engine had started marked as
/// a retry, is handed to the next run as turns marked the same, and a message never started is
/// handed unmarked; each once.
#[test]
fn test_a_lost_runs_retry_is_queued_marked_on_the_next_run() {
    let mut world = World::new();
    world.mint(Some("owner-session"));
    world.enqueue_run();
    world.lose_incarnation_owing(vec![
        UnhandedMessage {
            retry: true,
            ..held("started", Delivery::Wake, None)
        },
        held("waiting", Delivery::Wake, None),
    ]);
    world.enqueue_incarnation(2);
    let turns: Vec<(Vec<String>, bool)> = world
        .turns(2)
        .into_iter()
        .map(|turn| (turn.message_ids, turn.retry))
        .collect();
    assert_eq!(
        turns,
        [
            (vec!["started".to_string()], true),
            (vec!["waiting".to_string()], false)
        ]
    );
}

/// A message held as a retry is queued as a turn marked as one; any other, unmarked.
#[test]
fn test_a_hand_over_marks_the_turn_of_a_retry() {
    let commands = super::queued_for(
        &handed(
            "claude-code",
            vec![
                UnhandedMessage {
                    retry: true,
                    ..held("m1", Delivery::Wake, None)
                },
                held("m2", Delivery::Wake, None),
            ],
        ),
        SESSION,
    );
    let marks: Vec<bool> = sent_as::<RunCommand, _>(commands)
        .into_iter()
        .map(|(_, command)| match command {
            RunCommand::QueueTurn(turn) => turn.retry,
            other => panic!("not a turn: {other:?}"),
        })
        .collect();
    assert_eq!(marks, [true, false]);
}

fn clear_due(engine: &str, ids: &[&str]) -> HandedOver {
    HandedOver {
        run: 1,
        engine: engine.to_string(),
        messages: Vec::new(),
        clear_ids: ids.iter().map(ToString::to_string).collect(),
    }
}

/// A clear owed a runner-hosted engine owes one `QueueClear` per clear on its run, in order; an
/// engine no runner hosts owes none.
#[test]
fn test_a_clear_due_owes_one_queue_clear_per_clear_for_a_hosted_engine_only() {
    let commands = super::queued_for(&clear_due("claude-code", &["c1", "c2"]), SESSION);
    let clears: Vec<QueueClear> = sent_as::<RunCommand, _>(commands)
        .into_iter()
        .map(|(_, command)| match command {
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
    assert!(!sent(super::queued_for(&clear_due("opencode", &["c1"]), SESSION)).is_empty());
}

/// One hand-over carrying both queues each clear before any turn, on the one run, in the
/// order the session names them.
#[test]
fn test_a_hand_over_of_clears_and_messages_queues_the_clears_first() {
    let both = HandedOver {
        clear_ids: vec!["c1".to_string()],
        ..handed("claude-code", vec![held("m1", Delivery::Wake, None)])
    };
    let queued: Vec<String> = sent_as::<RunCommand, _>(super::queued_for(&both, SESSION))
        .into_iter()
        .map(|(_, command)| match command {
            RunCommand::QueueClear(clear) => format!("clear:{}", clear.clear_id),
            RunCommand::QueueTurn(turn) => format!("turn:{}", turn.message_ids[0]),
            other => panic!("not a hand-over command: {other:?}"),
        })
        .collect();
    assert_eq!(queued, ["clear:c1", "turn:m1"]);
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

/// What a run gives up is told to its session as an undeliverable refused turn, one per
/// message, keeping the delivery and the sender it came with: the session holds it for no run.
#[test]
fn test_what_a_run_gives_up_is_told_to_its_session_as_undeliverable() {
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
            retry: false,
        }],
    };
    let commands = super::handed_back(&gave, "run-1");
    let told = sent(commands);
    let [(_, any)] = told.as_slice() else {
        panic!("one refused turn: {told:?}");
    };
    let refused = angzarr_embedded::markup::decode_message::<sessions::RecordTurnRefused>(any)
        .expect("a payload")
        .expect("a refused turn");
    assert!(refused.undeliverable, "never handed to a run again");
    assert_eq!(refused.message_id, "m1");
    assert_eq!(refused.delivery, Delivery::Urgent);
    assert_eq!(refused.sender.as_ref().unwrap().session, "parent");
    assert!(sent(super::handed_back(
        &runs::FeedGaveUp {
            session: "no".to_string(),
            ..gave
        },
        "run-1"
    ))
    .is_empty());
}
