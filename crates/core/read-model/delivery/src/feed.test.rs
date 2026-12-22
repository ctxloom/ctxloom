use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload, ProjectorHandler};
use runs::{
    run_root, EndCause, Face, RunEnded, RunEnqueued, RunEvent, RunMode, StopRequested,
    TurnConcluded, TurnConcludedOutcome, TurnDelivery, TurnFed, TurnQueued, RUN_DOMAIN,
};

use crate::{Deliveries, DeliveryModel, Owed, OwedEnd, OwedStop, OwedTurn, Owing};

const SESSION: &str = "11111111-1111-1111-1111-111111111111";

fn root() -> Uuid {
    run_root(SESSION, 1)
}

fn page(sequence: u64, event: RunEvent) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(event.to_any())),
        meta: None,
    }
}

fn book(root: Uuid, pages: Vec<EventPage>) -> EventBook {
    let next = pages
        .last()
        .map_or(0, |p| p.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

fn enqueued(face: Option<Face>) -> RunEvent {
    RunEvent::RunEnqueued(RunEnqueued {
        face,
        session: SESSION.to_string(),
        incarnation: 1,
        mode: RunMode::Interactive,
        grant: None,
        spec: None,
        owner: None,
        harp: String::new(),
        engine: String::new(),
        location: None,
    })
}

fn queued(ids: &[&str]) -> RunEvent {
    queued_as(ids, TurnDelivery::Wake)
}

/// A turn queued as a retry of a lost one.
fn queued_retry(ids: &[&str]) -> RunEvent {
    let RunEvent::TurnQueued(queued) = queued(ids) else {
        unreachable!("queued is a turn");
    };
    RunEvent::TurnQueued(TurnQueued {
        retry: true,
        ..queued
    })
}

fn retries(owed: &[Owed]) -> Vec<bool> {
    owed.iter()
        .map(|owed| match &owed.item {
            Owing::Turn(turn) => turn.retry,
            other => panic!("not a turn: {other:?}"),
        })
        .collect()
}

fn queued_as(ids: &[&str], delivery: TurnDelivery) -> RunEvent {
    RunEvent::TurnQueued(TurnQueued {
        prompt_ref: String::new(),
        resume: false,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery,
        session: SESSION.to_string(),

        requester: None,
        retry: false,
    })
}

fn fed(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::TurnFed(TurnFed {
        turn,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
    })
}

fn stopped() -> RunEvent {
    RunEvent::StopRequested(StopRequested {
        reason: "closed".to_string(),
        requester: None,
        cause: "closed".to_string(),
    })
}

fn ended() -> RunEvent {
    RunEvent::RunEnded(RunEnded {
        cause: EndCause::RunnerExit,
        exit_code: None,
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        session: SESSION.to_string(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 0,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),
        exit_signal: None,

        unfinished_messages: Vec::new(),
    })
}

/// A feed that has folded `events` as the pages of the run stream, from sequence 0.
fn fold(events: Vec<RunEvent>) -> Deliveries {
    let pages = events
        .into_iter()
        .enumerate()
        .map(|(at, event)| page(at as u64, event))
        .collect();
    let mut feed = Deliveries::new();
    feed.project(&book(root(), pages)).unwrap();
    feed
}

/// The sequences of what is owed, in order.
fn sequences(owed: &[Owed]) -> Vec<u64> {
    owed.iter().map(|o| o.sequence).collect()
}

/// The message ids of the turns owed, in order.
fn turn_ids(owed: &[Owed]) -> Vec<Vec<String>> {
    owed.iter()
        .filter_map(|o| match &o.item {
            Owing::Turn(turn) => Some(turn.message_ids.clone()),
            _ => None,
        })
        .collect()
}

/// A turn queued after the run's enqueue is owed, with the facts a client feeds it from: its sequence, messages, delivery and addressee.
#[test]
fn a_queued_turn_is_owed_with_what_the_client_feeds_it_from() {
    let feed = fold(vec![enqueued(None), queued(&["m1", "m2"])]);
    assert_eq!(
        feed.owed(&root(), 0),
        vec![Owed {
            sequence: 1,
            item: Owing::Turn(OwedTurn {
                prompt_ref: String::new(),
                resume: false,
                message_ids: vec!["m1".to_string(), "m2".to_string()],
                delivery: TurnDelivery::Wake,
                session: SESSION.to_string(),
                retry: false,
            }),

            held: false,

            attempts: 0,
        }]
    );
}

/// The turns owed after a sequence are those queued past it, oldest first, and the sequence itself is not owed again.
#[test]
fn owed_lists_the_turns_queued_after_a_sequence_in_order() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        queued(&["b"]),
        queued(&["c"]),
    ]);
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![1, 2, 3]);
    assert_eq!(sequences(&feed.owed(&root(), 1)), vec![2, 3]);
    assert_eq!(sequences(&feed.owed(&root(), 3)), Vec::<u64>::new());
    assert_eq!(
        turn_ids(&feed.owed(&root(), 1)),
        vec![vec!["b".to_string()], vec!["c".to_string()]]
    );
}

/// A turn queued on a stream before its enqueue sits at sequence 0, and an `after` of 0 (the client has handled none) still owes it.
#[test]
fn a_turn_at_sequence_zero_is_owed_to_a_client_that_has_handled_none() {
    let feed = fold(vec![queued(&["early"]), enqueued(None)]);
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![0]);
}

/// A TurnFed removes the turn it answers, by the sequence of the TurnQueued, and leaves the others.
#[test]
fn a_turn_fed_removes_its_turn_and_only_that_one() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        queued(&["b"]),
        fed(1, &["a"]),
    ]);
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![2]);
}

/// A TurnFed for a turn the fold does not hold changes nothing.
#[test]
fn a_turn_fed_for_an_unknown_turn_changes_nothing() {
    let feed = fold(vec![enqueued(None), queued(&["a"]), fed(9, &["z"])]);
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![1]);
}

/// A stop request is owed in its place among the turns, with the reason, requester and cause it recorded.
#[test]
fn a_stop_request_is_owed_in_order_among_the_turns() {
    let feed = fold(vec![enqueued(None), queued(&["a"]), stopped()]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), vec![1, 2]);
    assert_eq!(
        owed[1].item,
        Owing::Stop(OwedStop {
            reason: "closed".to_string(),
            requester: None,
            cause: "closed".to_string(),
        })
    );
}

/// RunEnded ends the list: only the end is owed, whatever turns and stops preceded it unanswered, and nothing is owed past it.
#[test]
fn a_run_ended_ends_the_list() {
    let feed = fold(vec![enqueued(None), queued(&["a"]), stopped(), ended()]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), vec![3]);
    assert_eq!(
        owed[0].item,
        Owing::End(OwedEnd {
            cause: EndCause::RunnerExit,
        })
    );
    assert!(feed.owed(&root(), 3).is_empty());
}

/// The feed of a run it has never seen owes nothing, and has no face.
#[test]
fn an_unknown_run_owes_nothing() {
    let feed = Deliveries::new();
    assert!(feed.owed(&root(), 0).is_empty());
    assert_eq!(feed.face(&root()), None);
}

/// The run's face is what its enqueue recorded; an enqueue that recorded none reads as driven.
#[test]
fn the_face_is_the_enqueues_and_an_absent_one_reads_as_driven() {
    let terminal = fold(vec![enqueued(Some(Face::Terminal))]);
    assert_eq!(terminal.face(&root()), Some(Face::Terminal));
    let bare = fold(vec![enqueued(None)]);
    assert_eq!(bare.face(&root()), Some(Face::Driven));
}

/// Each run is its own feed: another run's turns are not owed to this one.
#[test]
fn runs_do_not_share_a_feed() {
    let other = run_root(SESSION, 2);
    let mut feed = fold(vec![enqueued(None), queued(&["a"])]);
    feed.project(&book(other.clone(), vec![page(0, enqueued(None))]))
        .unwrap();
    assert!(feed.owed(&other, 0).is_empty());
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![1]);
}

/// Folding history acts on nothing and is repeatable: the same pages fold to the same answer in a fresh feed, and folding them in two books equals one.
#[test]
fn history_folds_the_same_however_it_is_handed_over() {
    let events = vec![
        enqueued(None),
        queued(&["a"]),
        queued(&["b"]),
        fed(1, &["a"]),
    ];
    let whole = fold(events.clone());
    let again = fold(events.clone());
    let mut split = Deliveries::new();
    let pages: Vec<EventPage> = events
        .into_iter()
        .enumerate()
        .map(|(at, event)| page(at as u64, event))
        .collect();
    split.project(&book(root(), pages[..2].to_vec())).unwrap();
    split.project(&book(root(), pages[2..].to_vec())).unwrap();
    assert_eq!(whole.owed(&root(), 0), again.owed(&root(), 0));
    assert_eq!(whole.owed(&root(), 0), split.owed(&root(), 0));
}

/// A purge's tombstone closes the run's stream: what the feed held of it leaves, and what follows starts afresh.
#[test]
fn a_tombstone_closes_the_run() {
    let mut feed = fold(vec![enqueued(None), queued(&["a"])]);
    let mut closed = book(root(), vec![tombstone::page(2), page(3, queued(&["b"]))]);
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(4));
    feed.project(&closed).unwrap();
    assert_eq!(sequences(&feed.owed(&root(), 0)), vec![3]);
}

/// The model is a projector named run-feed: a book dispatched to it is folded, and an event it cannot read is its error.
#[test]
fn the_model_is_a_projector_that_folds_the_run_domain() {
    let model = DeliveryModel::default();
    assert_eq!(model.name(), "delivery");
    ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(
            root(),
            vec![page(0, enqueued(None)), page(1, queued(&["a"]))],
        )),
    }))
    .unwrap();
    assert_eq!(sequences(&model.delivery().owed(&root(), 0)), vec![1]);
    let stranger = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: Some(event_page::Body::Event(Any {
            type_url: "/toy.v1.Stranger".to_string(),
            value: vec![].into(),
        })),
        meta: None,
    };
    let other = run_root(SESSION, 9);
    let error = ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(other, vec![stranger])),
    }))
    .unwrap_err();
    assert!(!error.code.is_empty());
}

/// A fold moves the model's position, a reader that read it before the fold is told it changed at once, and a read off the worker sees the fold.
#[test]
fn a_fold_moves_the_position_and_is_read_off_the_worker() {
    let model = DeliveryModel::default();
    let before = model.position();
    ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(
            root(),
            vec![page(0, enqueued(None)), page(1, queued(&["a"]))],
        )),
    }))
    .unwrap();
    assert!(model.position() > before);
    assert_eq!(ready(model.changed(before)), model.position());
    let seen = ready(model.read_off_worker(|feed| sequences(&feed.owed(&root(), 0))));
    assert_eq!(seen, vec![1]);
}

fn turn_completed(turn: u64) -> RunEvent {
    turn_completed_naming(turn, &[])
}

fn turn_completed_naming(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::TurnConcluded(TurnConcluded {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),
        session: String::new(),
        owner: None,
        harp: String::new(),
        incarnation: 0,
        outcome: TurnConcludedOutcome::Completed(Default::default()),
    })
}

/// Every hand is owed as a turn at its own sequence, carrying its kind, oldest first: a steer
/// or an interrupt behind an open turn is no item of another shape.
#[test]
fn hands_of_every_kind_are_owed_as_turns_oldest_first() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["m1"]),
        queued_as(&["m2"], TurnDelivery::Steer),
        queued_as(&["m3"], TurnDelivery::Interrupt),
        queued_as(&["m4"], TurnDelivery::Urgent),
        queued(&["m5"]),
    ]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), [1, 2, 3, 4, 5]);
    let kinds: Vec<TurnDelivery> = owed
        .iter()
        .map(|o| match &o.item {
            Owing::Turn(turn) => turn.delivery,
            other => panic!("not a turn: {other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            TurnDelivery::Wake,
            TurnDelivery::Steer,
            TurnDelivery::Interrupt,
            TurnDelivery::Urgent,
            TurnDelivery::Wake
        ]
    );
}

/// A steer's fed record removes it and not the turn it was queued behind.
#[test]
fn a_queued_steer_is_owed_until_it_is_fed() {
    let after = fold(vec![
        enqueued(None),
        queued(&["m1"]),
        queued_as(&["m2"], TurnDelivery::Steer),
        fed(2, &["m2"]),
    ]);
    assert_eq!(
        sequences(&after.owed(&root(), 0)),
        [1],
        "the turn is still owed"
    );
}

/// The turn a steer was queued behind ends before the steer is fed: the steer is the turn in
/// flight then, and still owed (never lost).
#[test]
fn a_steer_whose_turn_ended_before_the_feed_is_the_next_turn_and_still_owed() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["m1"]),
        fed(1, &["m1"]),
        queued_as(&["m2"], TurnDelivery::Steer),
        turn_completed_naming(1, &["m1"]),
    ]);
    assert_eq!(feed.in_flight(&root()), Some(3));
    assert_eq!(sequences(&feed.owed(&root(), 0)), [3]);
}

/// An end that names a steer's message ends the steer's turn along with the turn it rode: the
/// engine said it read the steer inside it.
#[test]
fn an_end_naming_a_steers_messages_ends_its_turn_too() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["m1"]),
        fed(1, &["m1"]),
        queued_as(&["m2"], TurnDelivery::Steer),
        fed(3, &["m2"]),
        queued(&["m3"]),
        turn_completed_naming(1, &["m1", "m2"]),
    ]);
    assert_eq!(feed.in_flight(&root()), Some(5));
    assert_eq!(sequences(&feed.owed(&root(), 0)), [5]);
}

/// The turn in flight is the oldest queued turn not ended; none when none is open or the run is
/// unknown.
#[test]
fn the_turn_in_flight_is_the_oldest_open_one() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["m1"]),
        queued(&["m2"]),
        turn_completed(1),
    ]);
    assert_eq!(feed.in_flight(&root()), Some(2));
    let none = fold(vec![enqueued(None), queued(&["m1"]), turn_completed(1)]);
    assert_eq!(none.in_flight(&root()), None);
    assert_eq!(Deliveries::new().in_flight(&root()), None);
}

fn refused(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::FeedRefused(runs::FeedRefused {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),
        held_lost: false,
    })
}

/// The refusal an engine exit holding the message records: not the engine's own answer.
fn held_lost(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::FeedRefused(runs::FeedRefused {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),
        held_lost: true,
    })
}

fn gave_up(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::FeedGaveUp(runs::FeedGaveUp {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),
        session: "s1".to_string(),
        messages: Vec::new(),
    })
}

/// A turn whose messages the engine refused stays owed at ITS OWN sequence, so a turn queued
/// after it does not overtake it, and is held (not told) until a turn ends or the engine starts one.
#[test]
fn test_a_refused_turn_stays_owed_at_its_original_position_held_until_a_turn_ends() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a", "b"]),
        queued(&["c"]),
        refused(1, &["a", "b"]),
    ]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), vec![1, 2], "{owed:?}");
    assert_eq!(
        owed.iter().map(|o| o.held).collect::<Vec<_>>(),
        [true, false]
    );
    let released = fold(vec![
        enqueued(None),
        queued(&["a", "b"]),
        queued(&["c"]),
        refused(1, &["a", "b"]),
        turn_completed(9),
    ]);
    let owed = released.owed(&root(), 0);
    assert_eq!(
        owed.iter().map(|o| o.held).collect::<Vec<_>>(),
        [false, false]
    );
    assert_eq!(turn_ids(&owed)[0], vec!["a".to_string(), "b".to_string()]);
}

/// A terminal run records its turns only as capture events (claude's Stop hook): the capture
/// `TurnEnded`, and `TurnFailed` for a failed turn, release the hold of a refused post as a
/// recorded turn end does.
#[test]
fn test_a_terminals_captured_turn_end_releases_the_hold_of_a_refused_post() {
    let ended = RunEvent::TurnEnded(runs::TurnEnded {
        prompt_id: "p1".to_string(),
        extra: Default::default(),
    });
    let failed = RunEvent::TurnFailed(runs::TurnFailed {
        prompt_id: "p1".to_string(),
        error: "rate_limit".to_string(),
        ..Default::default()
    });
    for end in [ended, failed] {
        let held = fold(vec![
            enqueued(Some(Face::Terminal)),
            queued(&["m1"]),
            refused(1, &["m1"]),
        ]);
        assert_eq!(
            held.owed(&root(), 0)
                .iter()
                .map(|o| o.held)
                .collect::<Vec<_>>(),
            [true]
        );
        let released = fold(vec![
            enqueued(Some(Face::Terminal)),
            queued(&["m1"]),
            refused(1, &["m1"]),
            end,
        ]);
        let owed = released.owed(&root(), 0);
        assert_eq!(sequences(&owed), vec![1], "{owed:?}");
        assert_eq!(owed.iter().map(|o| o.held).collect::<Vec<_>>(), [false]);
    }
}

/// A message the engine exited holding is owed at once, not held: the engine that held it is gone,
/// so the restarted engine, idle, is offered it without a turn having to end first.
#[test]
fn test_a_message_lost_with_an_exited_engine_is_offered_at_once_not_held() {
    let feed = fold(vec![enqueued(None), queued(&["m"]), held_lost(1, &["m"])]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), vec![1], "{owed:?}");
    assert_eq!(owed.iter().map(|o| o.held).collect::<Vec<_>>(), [false]);
    let refused_by_engine = fold(vec![enqueued(None), queued(&["m"]), refused(1, &["m"])]);
    assert_eq!(
        refused_by_engine
            .owed(&root(), 0)
            .iter()
            .map(|o| o.held)
            .collect::<Vec<_>>(),
        [true],
        "an engine's own refusal is still held"
    );
}

/// A partly refused turn owes only the refused messages again at its position, whichever of the
/// fed and the refused records came first.
#[test]
fn test_a_partly_refused_turn_owes_only_the_refused_messages_at_its_position() {
    for events in [
        vec![
            enqueued(None),
            queued(&["a", "b"]),
            fed(1, &["a"]),
            refused(1, &["b"]),
        ],
        vec![
            enqueued(None),
            queued(&["a", "b"]),
            refused(1, &["b"]),
            fed(1, &["a"]),
        ],
    ] {
        let owed = fold(events).owed(&root(), 0);
        assert_eq!(sequences(&owed), vec![1]);
        assert_eq!(turn_ids(&owed), vec![vec!["b".to_string()]], "{owed:?}");
    }
}

/// A refused steer is owed again as a steer, at its own position, and a refusal of what is
/// unknown owes nothing.
#[test]
fn test_a_refused_steer_stays_a_steer_at_its_position_and_an_unknown_refusal_owes_nothing() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        queued_as(&["s"], TurnDelivery::Steer),
        refused(2, &["s"]),
    ]);
    let owed = feed.owed(&root(), 0);
    assert!(matches!(
        owed.last().map(|o| (&o.item, o.sequence)),
        Some((Owing::Turn(turn), 2))
            if turn.delivery == TurnDelivery::Steer && turn.message_ids == ["s"]
    ));
    assert!(fold(vec![enqueued(None), refused(9, &["z"])])
        .owed(&root(), 0)
        .is_empty());
}

/// A message the run gave up on (refused too many times) is owed no more: the session holds it
/// as a new delivery.
#[test]
fn test_a_given_up_message_is_owed_no_more() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a", "b"]),
        refused(1, &["a", "b"]),
        gave_up(1, &["a"]),
    ]);
    assert_eq!(
        turn_ids(&feed.owed(&root(), 0)),
        vec![vec!["b".to_string()]]
    );
    let gone = fold(vec![
        enqueued(None),
        queued(&["a"]),
        refused(1, &["a"]),
        gave_up(1, &["a"]),
    ]);
    assert!(gone.owed(&root(), 0).is_empty());
}

fn clear_queued(id: &str) -> RunEvent {
    RunEvent::ClearQueued(runs::ClearQueued {
        clear_id: id.to_string(),
        session: "s1".to_string(),
    })
}

fn clear_fed(id: &str) -> RunEvent {
    RunEvent::ClearFed(runs::ClearFed {
        clear_id: id.to_string(),
    })
}

/// A clear queued is owed at its sequence, in order among the turns, until the clear is recorded
/// fed.
#[test]
fn test_a_queued_clear_is_owed_in_order_until_it_is_fed() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        clear_queued("c1"),
        queued(&["b"]),
    ]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(sequences(&owed), vec![1, 2, 3]);
    assert!(matches!(&owed[1].item, Owing::Clear(c) if c.clear_id == "c1" && c.session == "s1"));
    let fed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        clear_queued("c1"),
        queued(&["b"]),
        clear_fed("c1"),
    ]);
    assert_eq!(sequences(&fed.owed(&root(), 0)), vec![1, 3]);
}

/// A message refused and then recorded fed again (the re-send was taken, or answered Already by a
/// held message) is owed no more: the feed stops telling it, and the next turn end tells nothing.
#[test]
fn test_a_refused_message_fed_again_is_owed_no_more() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        fed(1, &["a"]),
        refused(1, &["a"]),
        fed(1, &["a"]),
        turn_completed(9),
    ]);
    assert!(
        feed.owed(&root(), 0).is_empty(),
        "{:?}",
        feed.owed(&root(), 0)
    );
}

/// The count of refusals only goes up: a message refused, fed again and refused again has been refused
/// twice, so each refusal and each re-feed is recorded under a key of its own, and a feed that
/// recorded the second under the first's key would be answered DUPLICATE and never folded.
#[test]
fn test_the_refusal_count_survives_a_re_feed() {
    let feed = fold(vec![
        enqueued(None),
        queued(&["a"]),
        fed(1, &["a"]),
        refused(1, &["a"]),
        fed(1, &["a"]),
        refused(1, &["a"]),
    ]);
    let owed = feed.owed(&root(), 0);
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert_eq!(owed[0].attempts, 2);
}

// ---------------------------------------------------------- the feed kept in its projection

use std::sync::Arc;

use projection_ports::MemoryProjection;

fn projection() -> Arc<MemoryProjection> {
    Arc::new(MemoryProjection::new(
        <Deliveries as held_projection::Model>::SHAPE.expect("the run feed keeps a projection"),
    ))
}

/// A feed started over `store`: what a daemon start does.
fn started(store: &Arc<MemoryProjection>) -> DeliveryModel {
    DeliveryModel::stored(None, store.clone()).unwrap()
}

/// `events`, each as a book of its own at its sequence from `from`, handed to `feed`: the way a
/// run's commits reach the projector one at a time.
fn hand(feed: &DeliveryModel, from: u64, events: Vec<RunEvent>) {
    for (at, event) in events.into_iter().enumerate() {
        let sequence = from + at as u64;
        ready(feed.dispatch(&ProjectRequest {
            resequenced: false,
            events: Some(book(root(), vec![page(sequence, event)])),
        }))
        .unwrap();
    }
}

/// What the feed owes the run, in memory.
fn owed_in_memory(feed: &DeliveryModel) -> Vec<Owed> {
    feed.delivery().owed(&root(), 0)
}

/// A turn queued as a retry of a lost one is owed as one, and stays one when the engine refuses
/// part of it and across a restart; a turn queued otherwise is not.
#[test]
fn test_a_retry_turn_is_owed_marked_through_a_refusal_and_a_restart() {
    let events = vec![
        enqueued(None),
        queued_retry(&["a", "b"]),
        queued(&["c"]),
        refused(1, &["a"]),
    ];
    let feed = fold(events.clone());
    assert_eq!(retries(&feed.owed(&root(), 0)), [true, false]);
    let store = projection();
    hand(&started(&store), 0, events);
    let restored = started(&store);
    assert_eq!(retries(&owed_in_memory(&restored)), [true, false]);
}

/// A restart restores the feed from its projection and hands nothing again: the run's events a
/// restart is handed a second time (the catch-up from the stored mark can overlap by a book) are
/// passed over, so a refusal is not counted twice, which a refold from 0 would do.
#[test]
fn test_a_restart_does_not_refold_the_run_from_0() {
    let store = projection();
    let events = vec![
        enqueued(None),
        queued(&["a"]),
        fed(1, &["a"]),
        refused(1, &["a"]),
    ];
    hand(&started(&store), 0, events.clone());

    let feed = started(&store);
    assert_eq!(
        owed_in_memory(&feed)[0].attempts,
        1,
        "restored, not refolded"
    );
    hand(&feed, 0, events);
    assert_eq!(
        owed_in_memory(&feed)[0].attempts,
        1,
        "handed again, folded once"
    );
    assert_eq!(feed.delivery().face(&root()), Some(Face::Driven));
}

/// What a restarted feed owes is what a feed folded from 0 owes: the held and attempt marks, the
/// turn in flight and the face included.
#[test]
fn test_a_restored_feed_answers_as_a_refold_from_0_does() {
    let store = projection();
    let events = vec![
        enqueued(Some(Face::Terminal)),
        queued(&["a"]),
        queued(&["b"]),
        queued_as(&["c"], TurnDelivery::Steer),
        fed(1, &["a"]),
        refused(2, &["b"]),
        stopped(),
    ];
    hand(&started(&store), 0, events.clone());
    let restored = started(&store);
    let refolded = fold(events);
    assert_eq!(owed_in_memory(&restored), refolded.owed(&root(), 0));
    assert_eq!(
        restored.delivery().in_flight(&root()),
        refolded.in_flight(&root())
    );
    assert_eq!(restored.delivery().face(&root()), Some(Face::Terminal));
}

/// Turn prep asks the projection what is owed after a sequence (startup is also a turn prep): the
/// answer is the one the in-memory feed gives, before and after a restart.
#[test]
fn test_the_undelivered_turns_are_queried_from_the_projection_at_turn_prep_and_at_startup() {
    let store = projection();
    let live = started(&store);
    hand(
        &live,
        0,
        vec![
            enqueued(None),
            queued(&["a"]),
            queued(&["b"]),
            queued(&["c"]),
        ],
    );
    for after in [0, 1, 2, 3] {
        assert_eq!(
            live.owed_stored(&root(), after).unwrap(),
            live.delivery().owed(&root(), after),
            "turn prep after {after}"
        );
    }
    drop(live);

    let restarted = started(&store);
    assert_eq!(
        sequences(&restarted.owed_stored(&root(), 0).unwrap()),
        vec![1, 2, 3],
        "startup is a turn prep: the undelivered turns are still owed"
    );
}

/// A turn recorded fed is never owed again: not by the projection, not after a restart, and not
/// when the restart is handed its `TurnFed` a second time (a DUPLICATE answer delivers nothing).
#[test]
fn test_a_delivered_turn_is_never_owed_again() {
    let store = projection();
    let live = started(&store);
    hand(
        &live,
        0,
        vec![
            enqueued(None),
            queued(&["a"]),
            queued(&["b"]),
            fed(1, &["a"]),
        ],
    );
    assert_eq!(sequences(&live.owed_stored(&root(), 0).unwrap()), vec![2]);
    drop(live);

    let restarted = started(&store);
    assert_eq!(
        sequences(&restarted.owed_stored(&root(), 0).unwrap()),
        vec![2]
    );
    hand(&restarted, 3, vec![fed(1, &["a"])]);
    assert_eq!(
        sequences(&restarted.owed_stored(&root(), 0).unwrap()),
        vec![2]
    );
    assert_eq!(sequences(&owed_in_memory(&restarted)), vec![2]);
}

/// A run that ended owes its end alone, in the projection as in memory, across a restart.
#[test]
fn test_an_ended_run_owes_its_end_alone_after_a_restart() {
    let store = projection();
    hand(
        &started(&store),
        0,
        vec![enqueued(None), queued(&["a"]), ended()],
    );
    let restarted = started(&store);
    let owed = restarted.owed_stored(&root(), 0).unwrap();
    assert_eq!(sequences(&owed), vec![2]);
    assert!(matches!(owed[0].item, Owing::End(_)));
    assert_eq!(owed, owed_in_memory(&restarted));
    assert!(restarted.owed_stored(&root(), 2).unwrap().is_empty());
}

/// A purged run's tombstone deletes its rows: nothing of it is owed or restored.
#[test]
fn test_a_purged_run_is_forgotten_by_the_projection() {
    let store = projection();
    let live = started(&store);
    hand(&live, 0, vec![enqueued(None), queued(&["a"])]);
    let mut closed = book(root(), vec![tombstone::page(2)]);
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(3));
    ready(live.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(closed),
    }))
    .unwrap();
    assert!(live.owed_stored(&root(), 0).unwrap().is_empty());
    let restarted = started(&store);
    assert!(owed_in_memory(&restarted).is_empty());
    assert_eq!(restarted.delivery().face(&root()), None);
}

/// A restarted feed offers its catch-up the stored marks, so the catch-up is handed the run from
/// where the feed is, not from 0.
#[test]
fn test_the_catch_up_of_a_stored_feed_resumes_from_its_marks() {
    let store = projection();
    hand(&started(&store), 0, vec![enqueued(None), queued(&["a"])]);
    let positions = started(&store)
        .positions()
        .expect("a stored feed has positions");
    let marks = ready(positions.marks("delivery")).unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1, 2, "the next sequence owed on the run's stream");
}
