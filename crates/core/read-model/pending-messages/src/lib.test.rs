//! The pending messages. The streams are handed in
//! the orders a catch-up can hand them (no global position, S-d), to force the
//! cross-stream races.

use std::collections::BTreeMap;

use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload, ProjectorHandler};
use runs::{run_root, RunEnqueued, RunEvent, RunMode, TurnDelivery, TurnQueued, RUN_DOMAIN};
use sessions::{
    Delivery, MessageSent, MessagesDelivered, SessionClosed, SessionEvent, SessionRef,
    SessionReopened, SESSION_DOMAIN,
};

use crate::{catch_up, Buffered, Pending, PendingMessage, PendingMessages, Unfed};

/// The session stream root `n`, and its text as a run names its session.
fn session(n: u8) -> (Uuid, String) {
    let id = uuid::Uuid::from_bytes([n; 16]);
    (Uuid::from_bytes([n; 16]), id.hyphenated().to_string())
}

fn page(sequence: u64, any: Any) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(any)),
        meta: None,
    }
}

fn book(domain: &str, root: Uuid, pages: Vec<EventPage>) -> EventBook {
    let next = pages
        .last()
        .map_or(0, |p| p.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: Some(root),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
        ..Default::default()
    }
}

fn message(id: &str, delivery: Delivery) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        sender: Some(SessionRef {
            project_id: "calm-otter".to_string(),
            session: "owner".to_string(),
        }),
        in_reply_to: None,
        sender_turn: None,
    }
}

/// Session `n`'s stream: `events` from `first` on.
fn on_session(n: u8, first: u64, events: Vec<SessionEvent>) -> EventBook {
    let (root, _) = session(n);
    let pages = (first..)
        .zip(events)
        .map(|(sequence, event)| page(sequence, event.to_any()))
        .collect();
    book(SESSION_DOMAIN, root, pages)
}

fn sent(of: &PendingMessage) -> SessionEvent {
    SessionEvent::MessageSent(MessageSent {
        run: 0,
        face: sessions::Face::Driven,
        engine: String::new(),
        message_id: of.message_id.clone(),
        delivery: of.delivery,
        text: of.text.clone(),
        sender_turn: None,
        settled: false,
        sender: of.sender.clone(),
        in_reply_to: of.in_reply_to.clone(),
    })
}

/// The run of session `n`'s `incarnation`: enqueued, then a turn per entry
/// of `turns`, from `first` on (the enqueue only at 0).
fn on_run(n: u8, incarnation: u32, first: u64, turns: &[&[&str]]) -> EventBook {
    let (_, text) = session(n);
    let mut events = Vec::new();
    if first == 0 {
        events.push(RunEvent::RunEnqueued(RunEnqueued {
            face: None,
            session: text.clone(),
            incarnation,
            mode: RunMode::OneShot,
            grant: None,
            spec: None,
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        }));
    }
    for ids in turns {
        events.push(RunEvent::TurnQueued(TurnQueued {
            session: String::new(),
            prompt_ref: String::new(),
            resume: true,
            message_ids: ids.iter().map(|id| id.to_string()).collect(),
            delivery: TurnDelivery::Wake,

            requester: None,
        }));
    }
    let pages = (first..)
        .zip(events)
        .map(|(sequence, event)| page(sequence, event.to_any()))
        .collect();
    book(RUN_DOMAIN, run_root(&text, incarnation), pages)
}

/// A message is pending from its `MessageSent` onward, listed in the order sent and only under the session it was sent to.
#[test]
fn a_message_sent_is_pending_in_the_order_sent() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Wake),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1, m2]);
    assert!(pending.pending(&session(2).1).is_empty());
}

/// A message counts as sent whether it is still owed, delivered, carried by a turn or the session closed; only a message the session was never sent is not.
#[test]
fn a_message_once_sent_is_sent_however_it_ended() {
    let (carried, delivered, owed) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Wake),
        message("m3", Delivery::Wake),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(
            1,
            0,
            vec![
                sent(&carried),
                sent(&delivered),
                sent(&owed),
                SessionEvent::MessagesDelivered(MessagesDelivered {
                    message_ids: vec!["m2".to_string()],
                }),
            ],
        ))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    pending
        .project(&on_session(
            1,
            4,
            vec![SessionEvent::SessionClosed(SessionClosed::default())],
        ))
        .unwrap();
    let (_, text) = session(1);
    for id in ["m1", "m2", "m3"] {
        assert!(pending.has_sent(&text, id), "{id}");
    }
    assert!(!pending.has_sent(&text, "m4"), "never sent");
    assert!(
        !pending.has_sent(&session(2).1, "m1"),
        "sent to another session"
    );
}

/// A pending message keeps the id of the message it replies to, since there is one messaging system.
#[test]
fn a_message_holds_the_id_it_answers() {
    let answer = PendingMessage {
        in_reply_to: Some("q1".to_string()),
        ..message("a1", Delivery::Steer)
    };
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&answer)]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![answer]);
}

/// A turn that carries a message consumes it, so it is no longer pending.
#[test]
fn a_turn_queued_with_a_message_consumes_it() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Wake),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m2"]])).unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1]);
}

/// When a primary's hook delivers messages on its own stream (no run's turn carried them), those messages and only those stop being pending.
#[test]
fn a_delivery_on_the_session_consumes_the_messages_it_names() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Wake),
    );
    let mut pending = Pending::new();
    let delivered = SessionEvent::MessagesDelivered(MessagesDelivered {
        message_ids: vec!["m1".to_string()],
    });
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2), delivered]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m2]);
}

/// Streams are caught up in no common order, so a turn folded before the message it carries still consumes that message when it arrives.
#[test]
fn a_turn_folded_before_the_message_it_carries_still_consumes_it() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Pending::new();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
}

/// A run of another session consumes none of this session's messages.
#[test]
fn a_turn_of_another_session_consumes_nothing() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Pending::new();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    pending.project(&on_run(2, 1, 0, &[&["m1"]])).unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1]);
}

/// Later pages of a run stream, and later runs of the session, consume messages just as the first turn did.
#[test]
fn every_turn_of_every_run_of_the_session_consumes() {
    let (m1, m2, m3) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Wake),
        message("m3", Delivery::Wake),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2), sent(&m3)]))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    pending.project(&on_run(1, 1, 2, &[&["m2"]])).unwrap();
    pending.project(&on_run(1, 2, 0, &[&["m3"]])).unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
}

/// A closed session has nothing pending and nothing owed, since no turn will carry it.
#[test]
fn a_closed_session_has_nothing_pending() {
    let m1 = message("m1", Delivery::Steer);
    let mut pending = Pending::new();
    pending
        .project(&on_session(
            1,
            0,
            vec![
                sent(&m1),
                SessionEvent::SessionClosed(SessionClosed {
                    cause: "done".to_string(),
                    requester: None,
                    ..Default::default()
                }),
            ],
        ))
        .unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
    assert!(pending.owed().is_empty());
}

/// A session resumed after its close takes work again, as the aggregate folds it, so what is sent after the reopen is pending.
#[test]
fn a_reopened_session_has_its_later_messages_pending() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Steer),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(
            1,
            0,
            vec![
                sent(&m1),
                SessionEvent::SessionClosed(SessionClosed {
                    cause: "done".to_string(),
                    requester: None,
                    ..Default::default()
                }),
                SessionEvent::SessionReopened(SessionReopened {
                    cause: "resumed".to_string(),
                }),
                sent(&m2),
            ],
        ))
        .unwrap();
    let ids: Vec<String> = pending
        .pending(&session(1).1)
        .into_iter()
        .map(|message| message.message_id)
        .collect();
    assert_eq!(ids, ["m1", "m2"]);
}

/// A tombstone closes a stream: the session folded afresh holds only what follows it, and a tombstoned run or session leaves the model.
#[test]
fn a_stream_closed_by_a_tombstone_is_folded_afresh() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    let mut again = on_session(1, 3, vec![sent(&m1)]);
    again
        .pages
        .insert(0, angzarr_embedded::angzarr_ports::tombstone::page(2));
    pending.project(&again).unwrap();
    assert!(pending.pending(&session(1).1).is_empty(), "m1 carried");
    let mut gone = book(RUN_DOMAIN, run_root(&session(1).1, 1), Vec::new());
    gone.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    pending.project(&gone).unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1.clone()]);
    let mut gone = book(SESSION_DOMAIN, session(1).0, Vec::new());
    gone.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(4));
    pending.project(&gone).unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
}

/// What a driver acts on, the owed list, is exactly the sessions that have something pending.
#[test]
fn the_owed_are_the_sessions_with_something_pending() {
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let mut pending = Pending::new();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    pending.project(&on_session(2, 0, vec![sent(&m2)])).unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    assert_eq!(pending.owed(), vec![(session(2).1, vec![m2])]);
}

/// The model on the projector port folds the book it is handed, under the name `pending-messages`.
#[test]
fn the_projector_port_folds_the_book_it_is_handed() {
    let m1 = message("m1", Delivery::Wake);
    let model = PendingMessages::default();
    let request = ProjectRequest {
        events: Some(on_session(1, 0, vec![sent(&m1)])),
    };
    ready(model.dispatch(&request)).unwrap();
    assert_eq!(model.pending().pending(&session(1).1), vec![m1]);
    assert_eq!(model.name(), "pending-messages");
    let _ = catch_up();
}

/// The projection answers a stream, or a run stream's session, as the `Session` resource listing its pending messages with their delivery.
#[test]
fn the_projection_is_the_sessions_pending_messages_as_its_resource() {
    use prost::Message as _;
    let m1 = message("m1", Delivery::Wake);
    let m2 = message("m2", Delivery::Steer);
    let model = PendingMessages::default();
    let hand = |book| {
        ready(model.dispatch(&ProjectRequest { events: Some(book) }))
            .unwrap()
            .projection
            .expect("a view")
    };
    hand(on_session(1, 0, vec![sent(&m1), sent(&m2)]));
    let view = hand(on_run(1, 1, 0, &[&["m1"]]));
    assert_eq!(
        view.type_url,
        <daemon_proto::v1::Session as prost::Name>::type_url()
    );
    let resource = daemon_proto::v1::Session::decode(view.value.as_ref()).unwrap();
    assert_eq!(resource.uid, session(1).1);
    let pending: Vec<(&str, &str)> = resource
        .pending
        .iter()
        .map(|p| (p.message_id.as_str(), p.delivery.as_str()))
        .collect();
    assert_eq!(pending, [("m2", "steer")]);
}

/// A fill that records each gap it is asked and reads nothing.
#[derive(Default)]
struct Recording(std::sync::Mutex<Vec<(u64, u64)>>);

impl held_projection::Fill for Recording {
    fn pages<'a>(
        &'a self,
        _: &'a angzarr_embedded::v1::Cover,
        from: u64,
        to: u64,
    ) -> angzarr_embedded::angzarr_ports::BoxFuture<
        'a,
        Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError>,
    > {
        self.0.lock().unwrap().push((from, to));
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// A model given a fill asks it for the pages before a session book that starts past where the model is.
#[test]
fn a_filled_model_reads_a_gap_through_its_fill() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler;
    let fill = std::sync::Arc::new(Recording::default());
    let model = crate::PendingMessages::filled(fill.clone());
    let late = angzarr_embedded::v1::EventBook {
        cover: Some(angzarr_embedded::v1::Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes([7; 16])),
            edition: None,
        }),
        pages: vec![angzarr_embedded::v1::EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(2)),
            body: None,
            meta: None,
        }],
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(3)),
        ..Default::default()
    };
    angzarr_embedded::testing::block_on_ready(
        model.dispatch(&ProjectRequest { events: Some(late) }),
    )
    .unwrap();
    assert_eq!(*fill.0.lock().unwrap(), [(0, 2)]);
}

/// A steer the run takes into the turn in flight consumes its message as a turn that carried it does.
#[test]
fn a_message_joined_to_a_turn_in_flight_is_consumed() {
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let mut pending = Pending::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m2]);
    let joined = RunEvent::MessagesJoined(runs::MessagesJoined {
        turn: 1,
        message_ids: vec!["m2".to_string()],

        requester: None,
    });
    pending
        .project(&book(
            RUN_DOMAIN,
            run_root(&session(1).1, 1),
            vec![page(2, joined.to_any())],
        ))
        .unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
}

// ---------------------------------------------------------------- the buffer
//
// A turn recorded and not recorded fed is buffered (owner redesign
// 2026-12-05): the feed takes the entries in order and records TurnFed.

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
}

/// Run `incarnation` of session `n`, `events` from `first` on.
fn on_run_events(n: u8, incarnation: u32, first: u64, events: Vec<RunEvent>) -> EventBook {
    let (_, text) = session(n);
    let pages = (first..)
        .zip(events)
        .map(|(sequence, event)| page(sequence, event.to_any()))
        .collect();
    book(RUN_DOMAIN, run_root(&text, incarnation), pages)
}

fn enqueued(n: u8, incarnation: u32) -> RunEvent {
    RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: session(n).1,
        incarnation,
        mode: RunMode::OneShot,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
}

fn queued(of: &[&str]) -> RunEvent {
    RunEvent::TurnQueued(TurnQueued {
        session: String::new(),
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids(of),
        delivery: TurnDelivery::Wake,

        requester: None,
    })
}

fn joined(turn: u64, of: &[&str]) -> RunEvent {
    RunEvent::MessagesJoined(runs::MessagesJoined {
        turn,
        message_ids: ids(of),

        requester: None,
    })
}

fn fed(turn: u64, of: &[&str]) -> RunEvent {
    RunEvent::TurnFed(runs::TurnFed {
        turn,
        message_ids: ids(of),
    })
}

fn ended() -> RunEvent {
    ended_owing(&[])
}

/// A run's end, owing `unfinished` again: what the run aggregate reports of the
/// messages of its turns recorded and never taken, the one decision of what is
/// pending again.
fn ended_owing(unfinished: &[&str]) -> RunEvent {
    RunEvent::RunEnded(runs::RunEnded {
        cause: runs::EndCause::RunnerLoss,
        exit_code: None,
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        session: String::new(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: ids(unfinished),
        viewed_trees: Vec::new(),

        unfinished_messages: Vec::new(),
    })
}

fn run_text(n: u8, incarnation: u32) -> String {
    let root = run_root(&session(n).1, incarnation);
    uuid::Uuid::from_slice(&root.value)
        .unwrap()
        .hyphenated()
        .to_string()
}

fn entry(turn: u64, messages: &[&PendingMessage], steers: bool) -> Unfed {
    Unfed {
        turn,
        messages: messages.iter().map(|m| (*m).clone()).collect(),
        steers,
        into_turn: turn,
    }
}

/// A join's entry: recorded by the page at `turn`, into the turn `into`.
fn joined_entry(turn: u64, into: u64, messages: &[&PendingMessage]) -> Unfed {
    Unfed {
        into_turn: into,
        ..entry(turn, messages, true)
    }
}

/// Session 1 sent `messages`, and run 1 recorded `events` (after its enqueue).
fn buffered(messages: &[&PendingMessage], events: Vec<RunEvent>) -> Pending {
    let mut pending = Pending::new();
    pending
        .project(&on_session(
            1,
            0,
            messages.iter().map(|m| sent(m)).collect(),
        ))
        .unwrap();
    let mut all = vec![enqueued(1, 1)];
    all.extend(events);
    pending.project(&on_run_events(1, 1, 0, all)).unwrap();
    pending
}

/// A queued turn is buffered whole, numbered by the page that recorded it, until a fed record drops it; its messages are consumed either way.
#[test]
fn a_turn_queued_is_unfed_until_a_turn_fed_drops_it() {
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let mut pending = buffered(&[&m1, &m2], vec![queued(&["m1", "m2"])]);
    let run = run_text(1, 1);
    assert_eq!(pending.unfed(&run), vec![entry(1, &[&m1, &m2], false)]);
    assert!(pending.pending(&session(1).1).is_empty(), "consumed");
    pending
        .project(&on_run_events(1, 1, 2, vec![fed(1, &["m1", "m2"])]))
        .unwrap();
    assert!(pending.unfed(&run).is_empty());
    assert!(pending.unfed_runs().is_empty());
}

/// A steer joined into the turn in flight is a buffer entry of its own, fed as a steer, whose entry names the turn it joined beside the page that recorded the join.
#[test]
fn a_joined_steer_is_an_entry_of_its_own_fed_as_a_steer() {
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let pending = buffered(&[&m1, &m2], vec![queued(&["m1"]), joined(1, &["m2"])]);
    assert_eq!(
        pending.unfed(&run_text(1, 1)),
        vec![entry(1, &[&m1], false), joined_entry(2, 1, &[&m2])]
    );
}

/// A partial feed's record drops the prefix it fed, and what is left is fed as steers since the turn's first message was fed already.
#[test]
fn a_fed_prefix_leaves_the_rest_of_the_turn_to_be_fed_as_steers() {
    let (m1, m2, m3) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Wake),
        message("m3", Delivery::Steer),
    );
    let pending = buffered(
        &[&m1, &m2, &m3],
        vec![queued(&["m1", "m2", "m3"]), fed(1, &["m1"])],
    );
    assert_eq!(
        pending.unfed(&run_text(1, 1)),
        vec![entry(1, &[&m2, &m3], true)]
    );
}

/// A turn the engine started, completed, failed or interrupted was fed whatever the fed record says, and is owed no more.
#[test]
fn a_turn_the_engine_started_or_ended_is_no_longer_unfed() {
    let m1 = message("m1", Delivery::Wake);
    let started = RunEvent::TurnStartedRecorded(runs::TurnStartedRecorded {
        turn: 1,
        message_ids: ids(&["m1"]),
    });
    let completed = RunEvent::TurnCompletedRecorded(runs::TurnCompletedRecorded {
        turn: 1,
        message_ids: ids(&["m1"]),
        ..Default::default()
    });
    let failed = RunEvent::TurnFailedRecorded(runs::TurnFailedRecorded {
        turn: 1,
        class: runs::TurnFailureClass::EngineError,
        detail: String::new(),
        message_ids: ids(&["m1"]),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
        incarnation: 0,
    });
    let cut = RunEvent::TurnInterrupted(runs::TurnInterrupted {
        turn: 1,
        message_ids: ids(&["m1"]),
        ..Default::default()
    });
    for (name, event) in [
        ("started", started),
        ("completed", completed),
        ("failed", failed),
        ("interrupted", cut),
    ] {
        let pending = buffered(&[&m1], vec![queued(&["m1"]), event]);
        assert!(pending.unfed(&run_text(1, 1)).is_empty(), "{name}");
    }
}

/// What a run's end owes again (`unfinished`: the messages of its turns the engine never started, those recorded fed included) is pending again for the session's next run; what the engine took stays consumed.
#[test]
fn an_ended_run_gives_back_what_was_recorded_fed_and_never_taken() {
    let (m1, m2, m3) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Wake),
        message("m3", Delivery::Wake),
    );
    let started = RunEvent::TurnStartedRecorded(runs::TurnStartedRecorded {
        turn: 1,
        message_ids: ids(&["m1"]),
    });
    let mut pending = buffered(
        &[&m1, &m2, &m3],
        vec![
            queued(&["m1"]),
            fed(1, &["m1"]),
            started,
            queued(&["m2"]),
            fed(4, &["m2"]),
            queued(&["m3"]),
        ],
    );
    assert!(pending.pending(&session(1).1).is_empty());
    pending
        .project(&on_run_events(1, 1, 7, vec![ended_owing(&["m2", "m3"])]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m2, m3]);
    assert!(pending.unfed(&run_text(1, 1)).is_empty());
    assert!(pending.unfed_runs().is_empty());
}

/// A message recorded fed is not fed again while the run lives: the fed record drops it from the buffer the feed reads, though the run still owes it back if it ends before the engine takes it.
#[test]
fn a_message_recorded_fed_is_no_longer_unfed_while_its_run_lives() {
    let m1 = message("m1", Delivery::Wake);
    let pending = buffered(&[&m1], vec![queued(&["m1"]), fed(1, &["m1"])]);
    assert!(pending.unfed(&run_text(1, 1)).is_empty());
    assert!(pending.pending(&session(1).1).is_empty());
}

/// A turn failed because its host was lost is the run's loss, not a feed or a take, so messages never taken are still given back when the run ends, those recorded fed too.
#[test]
fn a_turn_failed_by_the_loss_of_its_host_does_not_count_as_taken() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let lost = |of: &[&str]| {
        RunEvent::TurnFailedRecorded(runs::TurnFailedRecorded {
            turn: 1,
            class: runs::TurnFailureClass::RunnerLost,
            detail: String::new(),
            message_ids: ids(of),
            harp: String::new(),
            owner: None,
            session: String::new(),
            engine: String::new(),
            incarnation: 0,
        })
    };
    let mut pending = buffered(
        &[&m1, &m2],
        vec![
            queued(&["m1"]),
            fed(1, &["m1"]),
            queued(&["m2"]),
            lost(&["m1"]),
            lost(&["m2"]),
        ],
    );
    assert_eq!(
        pending.unfed(&run_text(1, 1)),
        vec![entry(3, &[&m2], false)]
    );
    pending
        .project(&on_run_events(1, 1, 6, vec![ended_owing(&["m1", "m2"])]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1, m2]);
}

/// A fed record that follows the run's end (the run ended between feed and record) changes
/// nothing: what the end owed stays pending, since the run's `unfinished` is the one decision.
#[test]
fn a_fed_record_after_the_runs_end_does_not_undo_what_the_end_owed() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let mut pending = buffered(
        &[&m1, &m2],
        vec![queued(&["m1"]), queued(&["m2"]), ended_owing(&["m1", "m2"])],
    );
    assert_eq!(pending.pending(&session(1).1), vec![m1.clone(), m2.clone()]);
    pending
        .project(&on_run_events(1, 1, 4, vec![fed(1, &["m1"])]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1, m2]);
    assert!(pending.unfed_runs().is_empty());
}

/// The entries no fed record has dropped are listed for a live run until a fed record names them, with no message resolved; an ended run feeds none, so lists none.
#[test]
fn the_buffered_entries_of_a_live_run_are_listed_for_the_migration() {
    let mut pending = buffered(
        &[],
        vec![queued(&["m1"]), queued(&["m2", "m3"]), fed(1, &["m1"])],
    );
    let live = run_text(1, 1);
    assert_eq!(
        pending.buffered_runs(),
        BTreeMap::from([(
            live.clone(),
            vec![Buffered {
                turn: 2,
                message_ids: ids(&["m2", "m3"])
            }]
        )])
    );
    pending
        .project(&on_run_events(1, 1, 4, vec![ended_owing(&["m2", "m3"])]))
        .unwrap();
    assert!(
        pending.buffered_runs().is_empty(),
        "an ended run feeds none"
    );
}

/// An entry whose `MessageSent` is not folded yet is withheld, and so is every entry behind it, to keep the feed's order.
#[test]
fn an_entry_whose_message_is_not_folded_yet_is_withheld_with_those_behind_it() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let mut pending = Pending::new();
    pending
        .project(&on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"]), joined(1, &["m2"])],
        ))
        .unwrap();
    let run = run_text(1, 1);
    assert!(pending.unfed(&run).is_empty(), "no message known");
    pending.project(&on_session(1, 0, vec![sent(&m2)])).unwrap();
    assert!(pending.unfed(&run).is_empty(), "m2 known, m1 not: in order");
    pending.project(&on_session(1, 1, vec![sent(&m1)])).unwrap();
    assert_eq!(
        pending.unfed(&run),
        vec![entry(1, &[&m1], false), joined_entry(2, 1, &[&m2])]
    );
}

/// A closed session is fed nothing, and a tombstone on the run stream drops what it held.
#[test]
fn a_closed_session_or_a_tombstoned_run_has_nothing_unfed() {
    let m1 = message("m1", Delivery::Wake);
    let mut closed = buffered(&[&m1], vec![queued(&["m1"])]);
    closed
        .project(&on_session(
            1,
            1,
            vec![SessionEvent::SessionClosed(SessionClosed {
                cause: "done".to_string(),
                requester: None,
                ..Default::default()
            })],
        ))
        .unwrap();
    assert!(closed.unfed(&run_text(1, 1)).is_empty());

    let mut gone = buffered(&[&m1], vec![queued(&["m1"])]);
    let mut tomb = book(RUN_DOMAIN, run_root(&session(1).1, 1), Vec::new());
    tomb.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(2));
    gone.project(&tomb).unwrap();
    assert!(gone.unfed(&run_text(1, 1)).is_empty());
}

/// Each run is its own buffer, listed under its run root.
#[test]
fn every_run_with_something_unfed_is_listed_by_its_root() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let mut pending = buffered(&[&m1], vec![queued(&["m1"])]);
    pending.project(&on_session(2, 0, vec![sent(&m2)])).unwrap();
    pending
        .project(&on_run_events(
            2,
            1,
            0,
            vec![enqueued(2, 1), queued(&["m2"])],
        ))
        .unwrap();
    assert_eq!(
        pending.unfed_runs(),
        BTreeMap::from([
            (run_text(1, 1), vec![entry(1, &[&m1], false)]),
            (run_text(2, 1), vec![entry(1, &[&m2], false)]),
        ])
    );
}

/// The read work `read` did on `pending`, as the model counts it.
fn work_of<T>(pending: &Pending, read: impl FnOnce(&Pending) -> T) -> (T, usize) {
    use std::sync::atomic::Ordering::Relaxed;
    let before = pending.work.load(Relaxed);
    let out = read(pending);
    (out, pending.work.load(Relaxed) - before)
}

/// `settled` sessions, each sent one message that a run carried, fed and
/// ended (so each run is history), `extra_runs` more ended runs, and session
/// 250 holding one message nothing has carried.
fn with_history(settled: u8, extra_runs: u32) -> Pending {
    let mut pending = Pending::new();
    for n in 1..=settled {
        let id = format!("m{n}");
        pending
            .project(&on_session(n, 0, vec![sent(&message(&id, Delivery::Wake))]))
            .unwrap();
        let taken = RunEvent::TurnStartedRecorded(runs::TurnStartedRecorded {
            turn: 1,
            message_ids: ids(&[&id]),
        });
        let events = vec![
            enqueued(n, 1),
            queued(&[&id]),
            fed(1, &[&id]),
            taken,
            ended(),
        ];
        pending.project(&on_run_events(n, 1, 0, events)).unwrap();
        for incarnation in 2..2 + extra_runs {
            let events = vec![enqueued(n, incarnation), ended()];
            pending
                .project(&on_run_events(n, incarnation, 0, events))
                .unwrap();
        }
    }
    let open = message("open", Delivery::Wake);
    pending
        .project(&on_session(250, 0, vec![sent(&open)]))
        .unwrap();
    pending
}

/// Reading what is owed and which runs have something unfed costs the same however many runs have ended, so the per-round plan does not slow as history grows.
#[test]
fn reading_what_is_owed_costs_the_same_however_many_runs_have_ended() {
    let read = |p: &Pending| (p.owed(), p.unfed_runs());
    let (few, few_work) = work_of(&with_history(10, 1), read);
    let (many, many_work) = work_of(&with_history(10, 40), read);
    assert_eq!(few, many);
    assert_eq!(few.0.len(), 1);
    assert_eq!(few_work, many_work);
}

/// Reading what is owed visits only the sessions with something outstanding, not every settled session.
#[test]
fn reading_what_is_owed_visits_only_the_sessions_with_something_outstanding() {
    let (few, few_work) = work_of(&with_history(5, 1), Pending::owed);
    let (many, many_work) = work_of(&with_history(100, 1), Pending::owed);
    assert_eq!(few, many);
    assert_eq!(few_work, many_work);
}

/// The index of what runs carry follows a run's ids over its life: carried by a turn, given back at an unfed end (a late fed record does not carry it again), and owed after the run's tombstone.
#[test]
fn what_a_run_carries_follows_its_turns_its_end_and_its_tombstone() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Pending::new();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    pending
        .project(&on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"])],
        ))
        .unwrap();
    assert!(pending.owed().is_empty());
    // Ended with it owed: pending again.
    pending
        .project(&on_run_events(1, 1, 2, vec![ended_owing(&["m1"])]))
        .unwrap();
    assert_eq!(pending.owed(), vec![(session(1).1, vec![m1.clone()])]);
    // A fed record after the end changes nothing.
    pending
        .project(&on_run_events(1, 1, 3, vec![fed(1, &["m1"])]))
        .unwrap();
    assert_eq!(pending.owed(), vec![(session(1).1, vec![m1.clone()])]);
    // A tombstone of the run leaves it owed again.
    let (_, text) = session(1);
    let mut tomb = book(RUN_DOMAIN, run_root(&text, 1), vec![]);
    tomb.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(4));
    pending.project(&tomb).unwrap();
    assert_eq!(pending.owed(), vec![(session(1).1, vec![m1])]);
}
