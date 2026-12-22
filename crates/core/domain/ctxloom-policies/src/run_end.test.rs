//! The run-end policy end to end over one in-memory store: a run's end is
//! told to its session as the end of that incarnation.

use crate::message_turn::tests::{fact_book, run_cover, session_cover, session_text, World};
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::event_page;
use angzarr_embedded::CommandBookExt as _;
use angzarr_embedded::Driven;
use angzarr_embedded::{Payload, StreamRef};
use runs::{RecordLaunchFailed, RecordRunExited, RequestStop, RunCommand};
use sessions::{SessionEvent, SessionState};

/// The events on the session stream, in order.
fn session_events(world: &World) -> Vec<SessionEvent> {
    let cover = session_cover();
    let stream = StreamRef::try_from(&cover).unwrap();
    ready(angzarr_embedded::EventStore::read(
        &world.store,
        stream,
        0,
        None,
    ))
    .unwrap()
    .pages
    .iter()
    .map(|page| match &page.body {
        Some(event_page::Body::Event(event)) => SessionEvent::from_any(event).unwrap(),
        other => panic!("not a domain event: {other:?}"),
    })
    .collect()
}

/// The session as its stream folds.
fn session_state(world: &World) -> SessionState {
    let mut state = SessionState::default();
    for event in session_events(world) {
        sessions::apply(&mut state, &event, Default::default());
    }
    state
}

/// A start of the process: each receiver is handed what changed since its restart cursor
/// (`Since::Restart`), so the policy work a crash left owed is done.
fn restart(world: &World) {
    ready(Driven::new(world.kernel()).drive(&world.store, None, None)).unwrap();
}

/// The incarnation ends the session recorded, as (incarnation, cause).
fn ends(world: &World) -> Vec<(u32, String)> {
    session_events(world)
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
            _ => None,
        })
        .collect()
}

/// A run's end records the end of its session's incarnation, once, whatever
/// the cause says.
#[test]
fn test_run_end_records_the_sessions_incarnation_end_once() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.end_run();
    assert_eq!(ends(&world), [(1, "runner-exit".to_string())]);
    assert_eq!(session_state(&world).open_incarnation, None);
}

/// A run asked to stop records its stop cause on the end, and the session
/// ends the incarnation with it.
#[test]
fn test_a_stop_cause_is_the_incarnations_end_cause() {
    for cause in ["closed", "stopped", "drained", "restarted"] {
        let mut world = World::new();
        world.mint(None);
        world.enqueue_run();
        world.handle_run(angzarr_embedded::v1::CommandBook::command_of(
            run_cover(1),
            &RunCommand::from(RequestStop {
                reason: String::new(),
                requester: None,
                cause: cause.to_string(),
            }),
        ));
        world.end_run();
        assert_eq!(ends(&world), [(1, cause.to_string())], "{cause}");
    }
}

/// R-run-end-signal: an engine a signal killed, with no stop asked, ends the
/// incarnation with a cause that names the signal; a stop asked keeps its own.
#[test]
fn test_an_engine_killed_by_a_signal_ends_the_incarnation_with_it() {
    let killed = |stop: Option<&str>| {
        let mut world = World::new();
        world.mint(None);
        world.enqueue_run();
        if let Some(cause) = stop {
            world.handle_run(angzarr_embedded::v1::CommandBook::command_of(
                run_cover(1),
                &RunCommand::from(RequestStop {
                    reason: String::new(),
                    requester: None,
                    cause: cause.to_string(),
                }),
            ));
        }
        world.record_run(fact_book(
            run_cover(1),
            RecordRunExited {
                detail: String::new(),
                code: -1,
                signal: 9,
                diagnosis: Default::default(),
            },
            "exit:r",
        ));
        ends(&world)
    };
    assert_eq!(killed(None), [(1, "engine-killed:9".to_string())]);
    assert_eq!(killed(Some("stopped")), [(1, "stopped".to_string())]);
}

/// A launch that failed ends the incarnation `launch-failed`.
#[test]
fn test_a_failed_launch_ends_the_incarnation_launch_failed() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.record_run(fact_book(
        run_cover(1),
        RecordLaunchFailed {
            deterministic: false,
            detail: "no engine".to_string(),
            diagnosis: Default::default(),
        },
        "launch-failed:r",
    ));
    assert_eq!(ends(&world), [(1, "launch-failed".to_string())]);
}

/// An end for an incarnation that is no longer the session's open one (it was
/// ended already) records nothing more.
#[test]
fn test_an_end_for_an_incarnation_not_open_records_nothing() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.end_incarnation();
    world.end_run();
    assert_eq!(ends(&world), [(1, "runner-exit".to_string())]);
}

/// An unbound child lost mid-first-task: its run ended `orphaned` with the
/// task unfinished, and the fresh incarnation 2 owes the task again, once.
#[test]
fn test_an_unbound_childs_unfinished_task_is_pending_again_once() {
    let mut world = World::new();
    world.mint(Some("owner-session"));
    world.enqueue_run();
    world.handle_run(angzarr_embedded::v1::CommandBook::command_of(
        run_cover(1),
        &RunCommand::from(runs::QueueTurn {
            prompt_ref: String::new(),
            resume: false,
            message_ids: vec!["m1".to_string()],
            delivery: runs::TurnDelivery::Wake,
            requester: None,
            session: session_text(),
            retry: false,
        }),
    ));
    world.record_run(fact_book(
        run_cover(1),
        runs::RecordRunLost::runner_lost(Vec::new()),
        "runner-lost:r",
    ));
    assert_eq!(ends(&world), [(1, "orphaned".to_string())]);
    assert_eq!(session_state(&world).open_incarnation, Some(2));
    assert_eq!(
        session_state(&world).unhanded.len(),
        1,
        "held for the fresh run until its enqueue"
    );
    world.enqueue_incarnation(2);
    assert!(
        session_state(&world).unhanded.is_empty(),
        "handed to the fresh run on its enqueue"
    );
    assert_eq!(world.turns(2).len(), 1, "queued on the fresh run, once");
}

/// The wedge: the run's end committed but the session's end never did (the daemon died between
/// the two). The next start hands the policy the end it was owed, which records the session's, and
/// a second start records nothing more.
#[test]
fn test_a_lost_incarnation_end_is_recorded_when_the_policies_resume() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    // The first start saved each receiver's restart cursor.
    restart(&world);
    // The run's end commits and the process dies before the bus hands it to the policy.
    world.record_run_then_die(fact_book(
        run_cover(1),
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    ));
    assert_eq!(ends(&world), [], "the end was lost");
    assert_eq!(session_state(&world).open_incarnation, Some(1), "the wedge");

    restart(&world);
    assert_eq!(ends(&world), [(1, "runner-exit".to_string())]);
    assert_eq!(
        session_state(&world).open_incarnation,
        None,
        "no longer wedged"
    );
    restart(&world);
    assert_eq!(ends(&world), [(1, "runner-exit".to_string())], "once");
}

/// A run a lease's lapse ended is left to the daemon's follow-up of lapsed
/// runs, which ends its incarnation after the turns and checkout it lets go:
/// the policy tells the session nothing of it, and tells every other end.
#[test]
fn test_a_lapsed_runs_end_is_left_to_the_lapse_follow_up() {
    let ended = |detail: &str| runs::RunEnded {
        cause: runs::EndCause::RunnerLoss,
        exit_code: None,
        detail: detail.to_string(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        session: session_text(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),
        exit_signal: None,

        unfinished_messages: Vec::new(),
    };
    assert!(super::told(&ended(runs::LEASE_EXPIRED)).is_none());
    assert!(super::told(&ended("")).is_some());
}

/// A message of a started turn the run's end owes again keeps its retry mark in what it tells
/// the session, so the next run is told it is a retry; one never started stays unmarked.
#[test]
fn test_a_run_end_hands_back_the_retry_mark() {
    let owed = |id: &str, retry| runs::OwedMessage {
        message_id: id.to_string(),
        delivery: runs::TurnDelivery::Wake,
        requester: None,
        retry,
    };
    let ended = runs::RunEnded {
        incarnation: 1,
        session: "07070707-0707-0707-0707-070707070707".to_string(),
        unfinished: vec!["a".to_string(), "b".to_string()],
        cause: runs::EndCause::RunnerLoss,
        exit_code: None,
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        stop_cause: String::new(),
        native_bound: false,
        viewed_trees: Vec::new(),
        exit_signal: None,
        unfinished_messages: vec![owed("a", true), owed("b", false)],
    };
    let (_, fact) = super::told(&ended).expect("an end is told");
    let marks: Vec<(&str, bool)> = fact
        .unfinished_messages
        .iter()
        .map(|m| (m.message_id.as_str(), m.retry))
        .collect();
    assert_eq!(marks, [("a", true), ("b", false)]);
}

/// What a run's end owes again reaches the session as it was sent: a steer from a parent keeps its
/// delivery and sender, so it is handed back as that parent's steer, not as a wake from the user.
#[test]
fn test_a_run_end_hands_back_each_message_with_its_delivery_and_sender() {
    let ended = runs::RunEnded {
        incarnation: 1,
        session: "07070707-0707-0707-0707-070707070707".to_string(),
        unfinished: vec!["s1".to_string()],
        cause: runs::EndCause::RunnerLoss,
        exit_code: None,
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        stop_cause: String::new(),
        native_bound: false,
        viewed_trees: Vec::new(),
        exit_signal: None,
        unfinished_messages: vec![runs::OwedMessage {
            message_id: "s1".to_string(),
            delivery: runs::TurnDelivery::Steer,
            requester: Some(runs::Requester {
                project_id: "p".to_string(),
                session: "parent".to_string(),
            }),
            retry: false,
        }],
    };
    let (_, fact) = super::told(&ended).expect("an end is told");
    assert_eq!(
        fact.unfinished_messages,
        [sessions::UnhandedMessage {
            message_id: "s1".to_string(),
            delivery: sessions::Delivery::Steer,
            sender: Some(sessions::SessionRef {
                project_id: "p".to_string(),
                session: "parent".to_string(),
            }),
            retry: false,
        }]
    );
}
