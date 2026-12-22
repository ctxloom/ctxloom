//! What a terminal run owes its client, as the runner service reads it from
//! the run feed: the items after the sequence the client handled, and nothing
//! for a run that is not terminal-faced.

use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::Payload;
use delivery::Deliveries;
use runs::{
    run_root, Face, RunEnqueued, RunEvent, RunMode, StopRequested, TurnDelivery, TurnFed,
    TurnQueued, RUN_DOMAIN,
};

use super::{dues, Due};

const SESSION: &str = "11111111-1111-1111-1111-111111111111";

fn run_text() -> String {
    uuid::Uuid::from_slice(&run_root(SESSION, 1).value)
        .unwrap()
        .to_string()
}

fn enqueued(face: Face) -> RunEvent {
    RunEvent::RunEnqueued(RunEnqueued {
        face: Some(face),
        session: SESSION.to_string(),
        incarnation: 1,
        mode: RunMode::Interactive,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
}

fn queued(ids: &[&str]) -> RunEvent {
    RunEvent::TurnQueued(TurnQueued {
        prompt_ref: String::new(),
        resume: false,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery: TurnDelivery::Wake,
        session: SESSION.to_string(),

        requester: None,
        retry: false,
    })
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

/// The messages `ids` as the session's stream sent them, folded into `feed`.
fn sent(feed: &mut Deliveries, ids: &[String]) {
    feed.project(&sent_book(ids)).unwrap();
}

/// The session's stream holding the messages `ids`.
fn sent_book(ids: &[String]) -> EventBook {
    let pages: Vec<EventPage> = ids
        .iter()
        .enumerate()
        .map(|(at, id)| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(at as u64)),
            body: Some(event_page::Body::Event(
                sessions::SessionEvent::MessageSent(sessions::MessageSent {
                    message_id: id.clone(),
                    text: format!("text of {id}"),
                    delivery: sessions::Delivery::Wake,
                    run: 1,
                    face: sessions::Face::Driven,
                    engine: String::new(),
                    sender_turn: None,
                    settled: false,
                    requested: None,
                    sender: None,
                    in_reply_to: None,
                })
                .to_any(),
            )),
            meta: None,
        })
        .collect();
    EventBook {
        cover: Some(Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(
                *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        }),
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64)),
        pages,
        snapshot: None,
    }
}

/// The run's `events` folded, after the messages its turns name.
fn folded(events: Vec<RunEvent>) -> Deliveries {
    let mut named: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            RunEvent::TurnQueued(queued) => Some(queued.message_ids.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    named.sort();
    named.dedup();
    let mut feed = folded_before_its_messages(events);
    sent(&mut feed, &named);
    feed
}

/// The run's `events` folded, and no session's: the two streams are folded in no order.
fn folded_before_its_messages(events: Vec<RunEvent>) -> Deliveries {
    let pages: Vec<EventPage> = events
        .into_iter()
        .enumerate()
        .map(|(at, event)| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(at as u64)),
            body: Some(event_page::Body::Event(event.to_any())),
            meta: None,
        })
        .collect();
    let mut feed = Deliveries::new();
    feed.project(&EventBook {
        cover: Some(Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(run_root(SESSION, 1)),
            edition: None,
        }),
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64)),
        pages,
        snapshot: None,
    })
    .unwrap();
    feed
}

fn turn(sequence: u64, ids: &[&str]) -> Due {
    Due::Turn {
        sequence,
        session: SESSION.to_string(),
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery: super::wire_delivery(TurnDelivery::Wake),
        attempts: 0,
        retry: false,
    }
}

/// A turn queued as a retry of a lost one is owed as one, so the client's feed can tell the
/// engine; a turn queued otherwise is not.
#[test]
fn test_a_retry_turn_is_owed_marked_as_one() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued_retry(&["a"]),
        queued(&["b"]),
    ]);
    let marks: Vec<bool> = dues(&feed, &run_text(), 0)
        .unwrap()
        .iter()
        .map(|due| match due {
            Due::Turn { retry, .. } => *retry,
            other => panic!("not a turn: {other:?}"),
        })
        .collect();
    assert_eq!(marks, [true, false]);
}

/// A client that handled none (after 0) is owed every queued turn of its terminal run, in order.
#[test]
fn test_dues_after_zero_lists_every_owed_turn() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        queued(&["b", "c"]),
    ]);
    assert_eq!(
        dues(&feed, &run_text(), 0),
        Some(vec![turn(1, &["a"]), turn(2, &["b", "c"])])
    );
}

/// A client that handled up to sequence s is owed only what comes after s.
#[test]
fn test_dues_after_a_sequence_lists_only_later_items() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        queued(&["b"]),
    ]);
    assert_eq!(dues(&feed, &run_text(), 1), Some(vec![turn(2, &["b"])]));
}

/// A turn whose TurnFed was recorded is no longer owed, and a stop stays owed.
#[test]
fn test_dues_leave_a_fed_turn_and_keep_a_stop() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        RunEvent::TurnFed(TurnFed {
            turn: 1,
            message_ids: vec!["a".to_string()],
        }),
        RunEvent::StopRequested(StopRequested {
            reason: "closed".to_string(),
            requester: None,
            cause: "closed".to_string(),
        }),
    ]);
    assert_eq!(
        dues(&feed, &run_text(), 0),
        Some(vec![Due::Stop { sequence: 3 }])
    );
}

/// A queued turn is served with the wire number of its delivery, not the runs enum's own, so an
/// urgent turn reaches the runner as urgent.
#[test]
fn test_dues_carry_each_deliverys_wire_number() {
    use daemon_proto::ctxloom::r#type::v1::Delivery as Wire;
    for (delivery, wire) in [
        (TurnDelivery::Wake, Wire::Wake),
        (TurnDelivery::Steer, Wire::Steer),
        (TurnDelivery::Interrupt, Wire::Interrupt),
        (TurnDelivery::Urgent, Wire::Urgent),
    ] {
        assert_eq!(super::wire_delivery(delivery), wire as i32, "{delivery:?}");
    }
}

/// A run never seen owes this service nothing: it is served by the old path.
#[test]
fn test_dues_of_an_unseen_run_are_none() {
    assert_eq!(dues(&Deliveries::new(), &run_text(), 0), None);
}

/// A driven run's turns are announced one at a time: a later turn waits until
/// the earlier one is fed, and its stop is left to the daemon's own paths.
#[test]
fn test_a_driven_runs_dues_are_gated_in_order_and_leave_the_stop() {
    let driven = folded(vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        queued(&["b"]),
        RunEvent::StopRequested(::runs::StopRequested::default()),
    ]);
    let owed = dues(&driven, &run_text(), 0).unwrap();
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert!(matches!(&owed[0], Due::Turn { message_ids, .. } if message_ids == &["a"]));
    // The head announced and told, the next turn is still withheld.
    let told = owed[0].sequence();
    assert_eq!(dues(&driven, &run_text(), told), Some(Vec::new()));
}

/// The projection itself is a `RunOwed`: what its inline fold recorded is what the service reads, and a fold wakes a waiter on `changed`.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_the_delivery_projection_serves_dues_and_wakes_on_a_fold() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler as _;
    use delivery::DeliveryModel;

    use super::RunOwed;

    let model = DeliveryModel::default();
    assert_eq!(RunOwed::owed(&model, &run_text(), 0).await, None);
    let since = RunOwed::position(&model);
    let waiter = tokio::spawn({
        let model = model.clone();
        async move { RunOwed::changed(&model, since).await }
    });
    let pages = vec![
        EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
            body: Some(event_page::Body::Event(enqueued(Face::Terminal).to_any())),
            meta: None,
        },
        EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(1)),
            body: Some(event_page::Body::Event(queued(&["a"]).to_any())),
            meta: None,
        },
    ];
    model
        .dispatch(&ProjectRequest {
            resequenced: false,
            events: Some(EventBook {
                cover: Some(Cover {
                    aggregate: RUN_DOMAIN.to_string(),
                    root: Some(run_root(SESSION, 1)),
                    edition: None,
                }),
                next_sequence: Some(angzarr_embedded::v1::Sequence::at(2)),
                pages,
                snapshot: None,
            }),
        })
        .await
        .unwrap();
    assert!(waiter.await.unwrap() > since);
    // The turn is seen before the message it names: withheld, and the message's own fold wakes
    // who waits, which then finds it.
    assert_eq!(
        RunOwed::owed(&model, &run_text(), 0).await,
        Some(Vec::new())
    );
    let since = RunOwed::position(&model);
    model
        .dispatch(&ProjectRequest {
            resequenced: false,
            events: Some(sent_book(&["a".to_string()])),
        })
        .await
        .unwrap();
    assert!(RunOwed::position(&model) > since);
    assert_eq!(
        RunOwed::owed(&model, &run_text(), 0).await,
        Some(vec![turn(1, &["a"])])
    );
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

/// A steer, an interrupt and an urgent are owed as turns like a wake, each at its own sequence
/// and carrying its kind as the wire spells it: no item of another shape, and no cut told of
/// its own (the interrupt's message carries it).
#[test]
fn test_dues_carry_every_kind_as_a_turn_with_its_delivery() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued(&["m1"]),
        queued_as(&["m2"], TurnDelivery::Steer),
        queued_as(&["m3"], TurnDelivery::Interrupt),
        queued_as(&["m4"], TurnDelivery::Urgent),
    ]);
    let owed = dues(&feed, &run_text(), 0).unwrap();
    let kinds: Vec<(u64, i32)> = owed
        .iter()
        .map(|due| match due {
            Due::Turn {
                sequence, delivery, ..
            } => (*sequence, *delivery),
            other => panic!("not a turn: {other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (1, super::wire_delivery(TurnDelivery::Wake)),
            (2, super::wire_delivery(TurnDelivery::Steer)),
            (3, super::wire_delivery(TurnDelivery::Interrupt)),
            (4, super::wire_delivery(TurnDelivery::Urgent)),
        ]
    );
}

/// The feed hands the wakes queued behind an open turn oldest first and one at a time: the next
/// is announced only once the turn before it has ended, and none overtakes another.
#[test]
fn test_the_feed_hands_queued_wakes_oldest_first() {
    let mut events = vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        queued(&["b"]),
        queued(&["c"]),
    ];
    let mut handed = Vec::new();
    let mut fed_so_far = 0;
    loop {
        let owed = dues(&folded(events.clone()), &run_text(), 0).unwrap();
        let Some(Due::Turn {
            sequence,
            message_ids,
            ..
        }) = owed.first().cloned()
        else {
            break;
        };
        assert_eq!(owed.len(), 1, "one at a time: {owed:?}");
        handed.push(message_ids.clone());
        events.push(fed_turn(sequence, &[message_ids[0].as_str()]));
        events.push(completed_turn(sequence));
        fed_so_far += 1;
        assert!(fed_so_far <= 3);
    }
    assert_eq!(
        handed,
        [["a".to_string()], ["b".to_string()], ["c".to_string()]]
    );
}

fn completed_turn(turn: u64) -> RunEvent {
    RunEvent::TurnConcluded(::runs::TurnConcluded {
        turn,
        message_ids: Vec::new(),
        session: String::new(),
        owner: None,
        harp: String::new(),
        incarnation: 0,
        outcome: ::runs::TurnConcludedOutcome::Completed(Default::default()),
    })
}

/// A wake queued behind a turn the engine took and has not ended is not announced: the engine
/// would only hold it in its own queue, where a lost runner takes it with it and the run's end
/// finds it recorded fed. It stays owed, unfed and so pending, until the turn before it ends.
#[test]
fn test_a_wake_behind_a_fed_open_turn_is_withheld_until_that_turn_ends() {
    let mut events = vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        fed_turn(1, &["a"]),
        queued(&["b"]),
    ];
    assert_eq!(
        dues(&folded(events.clone()), &run_text(), 0),
        Some(Vec::new())
    );
    events.push(completed_turn(1));
    assert_eq!(
        dues(&folded(events), &run_text(), 0),
        Some(vec![turn(3, &["b"])])
    );
}

/// A turn the run gave up is never fed: it does not hold back the wakes queued after it (the
/// session hands its messages again as a new delivery behind it).
#[test]
fn test_a_wake_behind_a_turn_the_run_gave_up_is_announced() {
    let feed = folded(vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        RunEvent::FeedGaveUp(::runs::FeedGaveUp {
            turn: 1,
            message_ids: vec!["a".to_string()],
            ..Default::default()
        }),
        queued(&["a2"]),
    ]);
    assert_eq!(dues(&feed, &run_text(), 0), Some(vec![turn(3, &["a2"])]));
}

/// A steer queued behind a turn the engine already took is the oldest turn still owed: it is
/// announced at once, as a steer, though that turn is still open.
#[test]
fn test_a_steer_behind_a_fed_open_turn_is_announced_as_a_steer() {
    let feed = folded(vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        fed_turn(1, &["a"]),
        queued_as(&["s"], TurnDelivery::Steer),
    ]);
    let owed = dues(&feed, &run_text(), 0).unwrap();
    assert!(
        matches!(owed.as_slice(), [Due::Turn { sequence: 3, delivery, .. }]
            if *delivery == super::wire_delivery(TurnDelivery::Steer)),
        "{owed:?}"
    );
}

/// A clear owed is announced as a due, and gates a driven run's items like a turn: nothing queued
/// behind it is announced until the clear is recorded fed, so no turn lands in the old conversation.
#[test]
fn test_a_clear_gates_the_items_behind_it_on_a_driven_run() {
    let clear = RunEvent::ClearQueued(::runs::ClearQueued {
        clear_id: "c1".to_string(),
        session: SESSION.to_string(),
    });
    let feed = folded(vec![enqueued(Face::Driven), clear, queued(&["after"])]);
    let owed = dues(&feed, &run_text(), 0).unwrap();
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert!(
        matches!(&owed[0], Due::Clear { clear_id, session, .. } if clear_id == "c1" && session == SESSION),
        "{owed:?}"
    );
}

/// The turn's messages recorded fed: what the daemon records BEFORE it hands them to the engine, so
/// every refusal follows one.
fn fed_turn(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::TurnFed(::runs::TurnFed {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),
    })
}

fn refused_turn(turn: u64, ids: &[&str]) -> RunEvent {
    RunEvent::FeedRefused(::runs::FeedRefused {
        turn,
        message_ids: ids.iter().map(ToString::to_string).collect(),

        held_lost: false,
    })
}

/// A turn the engine refused keeps its place and is not told until a turn ends: nothing queued after it
/// is told before it, and told again it carries how many times it was refused.
#[test]
fn test_a_refused_turn_holds_its_place_and_is_told_again_after_a_turn_ends() {
    let events = vec![
        enqueued(Face::Driven),
        queued(&["a"]),
        queued(&["b"]),
        fed_turn(1, &["a"]),
        refused_turn(1, &["a"]),
    ];
    let feed = folded(events.clone());
    assert_eq!(
        dues(&feed, &run_text(), 0),
        Some(Vec::new()),
        "held, and b behind it"
    );
    let mut released = events;
    released.push(completed_turn(9));
    let owed = dues(&folded(released), &run_text(), 0).unwrap();
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert!(
        matches!(&owed[0], Due::Turn { message_ids, attempts: 1, .. } if message_ids == &["a"]),
        "{owed:?}"
    );
}

/// A turn the engine refused is owed to a client that attaches anew, even though the client's resume
/// point (it moved its hold before the post) is already past the turn: the run's own record says the
/// turn was refused and not fed since, so the client needs no memory of it across links. A turn that
/// was never refused stays behind the resume point.
#[test]
fn test_a_refused_turn_is_owed_below_the_resume_point_once_its_hold_is_released() {
    let events = vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        queued(&["b"]),
        fed_turn(1, &["a"]),
        refused_turn(1, &["a"]),
        RunEvent::TurnEnded(::runs::TurnEnded::default()),
    ];
    let owed = dues(&folded(events), &run_text(), 2).unwrap();
    assert_eq!(owed.len(), 1, "only the refused turn: {owed:?}");
    assert!(
        matches!(&owed[0], Due::Turn { sequence: 1, message_ids, attempts: 1, .. } if message_ids == &["a"]),
        "{owed:?}"
    );
}

/// A message refused, told again and fed, and refused again has been refused twice: the count only
/// goes up across feeds, so the second refusal is a fresh attempt the client is offered again.
#[test]
fn test_a_turn_refused_again_after_it_was_fed_again_carries_two_refusals() {
    let feed = folded(vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        fed_turn(1, &["a"]),
        refused_turn(1, &["a"]),
        RunEvent::TurnEnded(::runs::TurnEnded::default()),
        fed_turn(1, &["a"]),
        refused_turn(1, &["a"]),
        RunEvent::TurnEnded(::runs::TurnEnded::default()),
    ]);
    let owed = dues(&feed, &run_text(), 0).unwrap();
    assert!(
        matches!(&owed[..], [Due::Turn { attempts: 2, .. }]),
        "{owed:?}"
    );
}

/// A run's stream is folded in no order with its session's, so a queued turn can be seen before
/// the message it names. It is announced once a client attaches and never again, so it is not
/// announced until its text can be read (it would be opened, be fed nothing, and stall); nor is
/// what is queued behind it, which would overtake it. The stop and the end wait for no message.
#[test]
fn test_a_turn_is_not_announced_before_the_message_it_names_is_known() {
    for face in [Face::Terminal, Face::Driven] {
        let mut feed = folded_before_its_messages(vec![
            enqueued(face),
            queued(&["a"]),
            queued_as(&["b"], TurnDelivery::Steer),
        ]);
        assert_eq!(dues(&feed, &run_text(), 0), Some(vec![]), "{face:?}");
        sent(&mut feed, &["b".to_string()]);
        assert_eq!(dues(&feed, &run_text(), 0), Some(vec![]), "{face:?}");
        sent(&mut feed, &["a".to_string()]);
        let listed = dues(&feed, &run_text(), 0).unwrap();
        assert_eq!(listed.first(), Some(&turn(1, &["a"])), "{face:?}");
    }
    let stopped = folded_before_its_messages(vec![
        enqueued(Face::Terminal),
        queued(&["a"]),
        RunEvent::StopRequested(StopRequested {
            reason: "closed".to_string(),
            requester: None,
            cause: "closed".to_string(),
        }),
    ]);
    assert_eq!(
        dues(&stopped, &run_text(), 0),
        Some(vec![Due::Stop { sequence: 2 }])
    );
}
