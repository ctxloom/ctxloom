//! The pending messages. The streams are handed in
//! the orders a catch-up can hand them (no global position, S-d), to force the
//! cross-stream races.

use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload, ProjectorHandler};
use runs::{run_root, RunEnqueued, RunEvent, RunMode, TurnDelivery, TurnQueued, RUN_DOMAIN};
use sessions::{
    Delivery, MessageSent, SessionClosed, SessionEvent, SessionRef, SessionReopened, SESSION_DOMAIN,
};

use crate::messages::Pending;
use crate::{catch_up, Deliveries, DeliveryModel, PendingMessage};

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
        requested: None,
        sender: of.sender.clone(),
        in_reply_to: of.in_reply_to.clone(),
    })
}

/// The run of session `n`'s `incarnation`: enqueued, then a turn per entry
/// of `turns`, each recorded fed, from `first` on (the enqueue only at 0).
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
            resume: true,
            message_ids: ids.iter().map(|id| id.to_string()).collect(),
            delivery: TurnDelivery::Wake,

            requester: None,
            retry: false,
        }));
        events.push(RunEvent::TurnFed(runs::TurnFed {
            turn: 0,
            message_ids: ids.iter().map(|id| id.to_string()).collect(),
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
    let mut pending = Deliveries::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1, m2]);
    assert!(pending.pending(&session(2).1).is_empty());
}

/// A message counts as sent whether it is still owed, carried by a turn or the session closed; only a message the session was never sent is not.
#[test]
fn a_message_once_sent_is_sent_however_it_ended() {
    let (carried, delivered, owed) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Wake),
        message("m3", Delivery::Wake),
    );
    let mut pending = Deliveries::new();
    pending
        .project(&on_session(
            1,
            0,
            vec![sent(&carried), sent(&delivered), sent(&owed)],
        ))
        .unwrap();
    pending
        .project(&on_run(1, 1, 0, &[&["m1"], &["m2"]]))
        .unwrap();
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
    let mut pending = Deliveries::new();
    pending
        .project(&on_session(1, 0, vec![sent(&answer)]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![answer]);
}

/// A turn that carries a message consumes it, so it is no longer pending.
#[test]
fn a_turn_fed_with_a_message_consumes_it() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Wake),
    );
    let mut pending = Deliveries::new();
    pending
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m2"]])).unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m1]);
}

/// A child's launch holds its first task: the text is the launch's prompt, a
/// wake from the user, under the id the launch names, pending until a turn
/// feeds it; a launch with no task holds none.
#[test]
fn a_launchs_first_task_is_a_pending_wake_until_a_turn_feeds_it() {
    let launch = |prompt: &str, first_task: &str| {
        SessionEvent::AgentLaunched(sessions::AgentLaunched {
            launch: Some(sessions::AgentLaunch {
                prompt: prompt.to_string(),
                ..sessions::AgentLaunch::default()
            }),
            first_task: first_task.to_string(),
        })
    };
    let task = PendingMessage {
        message_id: "launch:c".to_string(),
        delivery: Delivery::Wake,
        text: "port it".to_string(),
        sender: None,
        in_reply_to: None,
        sender_turn: None,
    };
    let mut pending = Deliveries::new();
    pending
        .project(&on_session(1, 0, vec![launch("port it", "launch:c")]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![task.clone()]);
    assert_eq!(pending.sent(&session(1).1, "launch:c"), Some(&task));
    pending.project(&on_run(1, 1, 0, &[&["launch:c"]])).unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
    assert_eq!(pending.sent(&session(1).1, "launch:c"), Some(&task));

    let mut none = Deliveries::new();
    none.project(&on_session(2, 0, vec![launch("", "")]))
        .unwrap();
    assert!(none.pending(&session(2).1).is_empty());
}

/// Streams are caught up in no common order, so a turn folded before the message it carries still consumes that message when it arrives.
#[test]
fn a_turn_folded_before_the_message_it_carries_still_consumes_it() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Deliveries::new();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    assert!(pending.pending(&session(1).1).is_empty());
}

/// A run of another session consumes none of this session's messages.
#[test]
fn a_turn_of_another_session_consumes_nothing() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Deliveries::new();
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
    let mut pending = Deliveries::new();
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
    let mut pending = Deliveries::new();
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
    assert!(pending.messages.owed().is_empty());
}

/// A session resumed after its close takes work again, as the aggregate folds it, so what is sent after the reopen is pending.
#[test]
fn a_reopened_session_has_its_later_messages_pending() {
    let (m1, m2) = (
        message("m1", Delivery::Steer),
        message("m2", Delivery::Steer),
    );
    let mut pending = Deliveries::new();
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
    let mut pending = Deliveries::new();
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
    let mut pending = Deliveries::new();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    pending.project(&on_session(2, 0, vec![sent(&m2)])).unwrap();
    pending.project(&on_run(1, 1, 0, &[&["m1"]])).unwrap();
    assert_eq!(pending.messages.owed(), vec![(session(2).1, vec![m2])]);
}

/// The model on the projector port folds the book it is handed, under the name `pending-messages`.
#[test]
fn the_projector_port_folds_the_book_it_is_handed() {
    let m1 = message("m1", Delivery::Wake);
    let model = DeliveryModel::default();
    let request = ProjectRequest {
        resequenced: false,
        events: Some(on_session(1, 0, vec![sent(&m1)])),
    };
    ready(model.dispatch(&request)).unwrap();
    assert_eq!(model.delivery().pending(&session(1).1), vec![m1]);
    assert_eq!(model.name(), "delivery");
    let _ = catch_up();
}

/// The projection answers a stream, or a run stream's session, as the `Session` resource listing its pending messages with their delivery.
#[test]
fn the_projection_is_the_sessions_pending_messages_as_its_resource() {
    use prost::Message as _;
    let m1 = message("m1", Delivery::Wake);
    let m2 = message("m2", Delivery::Steer);
    let model = DeliveryModel::default();
    let hand = |book| {
        ready(model.dispatch(&ProjectRequest {
            events: Some(book),
            resequenced: false,
        }))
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
    let model = crate::DeliveryModel::filled(fill.clone());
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
    };
    angzarr_embedded::testing::block_on_ready(model.dispatch(&ProjectRequest {
        events: Some(late),
        resequenced: false,
    }))
    .unwrap();
    assert_eq!(*fill.0.lock().unwrap(), [(0, 2)]);
}

// ------------------------------------------------------------ the run's feed
//
// A turn recorded and not recorded fed is still pending: the feed records
// TurnFed before it hands the engine the message (rule 6).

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
        resume: true,
        message_ids: ids(of),
        delivery: TurnDelivery::Wake,

        requester: None,
        retry: false,
    })
}

fn queued_steer(of: &[&str]) -> RunEvent {
    RunEvent::TurnQueued(TurnQueued {
        resume: true,
        message_ids: ids(of),
        delivery: TurnDelivery::Steer,
        requester: None,
        retry: false,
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
        viewed_trees: Vec::new(),
        exit_signal: None,
        unfinished_messages: ids(unfinished)
            .into_iter()
            .map(|message_id| runs::OwedMessage {
                message_id,
                delivery: runs::TurnDelivery::Wake,
                requester: None,
                retry: false,
            })
            .collect(),
    })
}

/// Session 1 sent `messages`, and run 1 recorded `events` (after its enqueue).
fn buffered(messages: &[&PendingMessage], events: Vec<RunEvent>) -> Deliveries {
    let mut pending = Deliveries::new();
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
    assert_eq!(pending.pending(&session(1).1), vec![m3.clone()]);
    pending
        .project(&on_run_events(1, 1, 7, vec![ended_owing(&["m2", "m3"])]))
        .unwrap();
    assert_eq!(pending.pending(&session(1).1), vec![m2, m3]);
}

/// A turn failed because its host was lost is the run's loss, not a feed or a take, so messages never taken are still given back when the run ends, those recorded fed too.
#[test]
fn a_turn_failed_by_the_loss_of_its_host_does_not_count_as_taken() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let lost = |of: &[&str]| {
        RunEvent::TurnConcluded(runs::TurnConcluded {
            turn: 1,
            message_ids: ids(of),
            harp: String::new(),
            owner: None,
            session: String::new(),
            incarnation: 0,
            outcome: runs::TurnConcludedOutcome::Lost(runs::TurnConcludedLost {}),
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
    assert_eq!(pending.pending(&session(1).1), vec![m2.clone()]);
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
fn with_history(settled: u8, extra_runs: u32) -> Deliveries {
    let mut pending = Deliveries::new();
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

/// Reading what is owed costs the same however many runs have ended, so the per-round plan does not slow as history grows.
#[test]
fn reading_what_is_owed_costs_the_same_however_many_runs_have_ended() {
    let read = Pending::owed;
    let (few, few_work) = work_of(&with_history(10, 1).messages, read);
    let (many, many_work) = work_of(&with_history(10, 40).messages, read);
    assert_eq!(few, many);
    assert_eq!(few.len(), 1);
    assert_eq!(few_work, many_work);
}

/// Reading what is owed visits only the sessions with something outstanding, not every settled session.
#[test]
fn reading_what_is_owed_visits_only_the_sessions_with_something_outstanding() {
    let (few, few_work) = work_of(&with_history(5, 1).messages, Pending::owed);
    let (many, many_work) = work_of(&with_history(100, 1).messages, Pending::owed);
    assert_eq!(few, many);
    assert_eq!(few_work, many_work);
}

/// The index of what runs fed follows a run's ids over its life: fed, given back at an end that owes it (a late fed record does not carry it again), and owed after the run's tombstone.
#[test]
fn what_a_run_feeds_follows_its_turns_its_end_and_its_tombstone() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Deliveries::new();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    pending
        .project(&on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"]), fed(1, &["m1"])],
        ))
        .unwrap();
    assert!(pending.messages.owed().is_empty());
    // Ended with it owed: pending again.
    pending
        .project(&on_run_events(1, 1, 3, vec![ended_owing(&["m1"])]))
        .unwrap();
    assert_eq!(
        pending.messages.owed(),
        vec![(session(1).1, vec![m1.clone()])]
    );
    // A fed record after the end changes nothing.
    pending
        .project(&on_run_events(1, 1, 4, vec![fed(1, &["m1"])]))
        .unwrap();
    assert_eq!(
        pending.messages.owed(),
        vec![(session(1).1, vec![m1.clone()])]
    );
    // A tombstone of the run leaves it owed again.
    let (_, text) = session(1);
    let mut tomb = book(RUN_DOMAIN, run_root(&text, 1), vec![]);
    tomb.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(4));
    pending.project(&tomb).unwrap();
    assert_eq!(pending.messages.owed(), vec![(session(1).1, vec![m1])]);
}

/// A tombstoned run stream takes what it fed with it: a message only it fed is pending again.
#[test]
fn a_tombstoned_run_gives_back_what_it_fed() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = buffered(&[&m1], vec![queued(&["m1"]), fed(1, &["m1"])]);
    assert!(pending.messages.owed().is_empty());
    let mut tomb = book(RUN_DOMAIN, run_root(&session(1).1, 1), vec![]);
    tomb.pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(3));
    pending.project(&tomb).unwrap();
    assert_eq!(pending.messages.owed(), vec![(session(1).1, vec![m1])]);
}

// ------------------------------------------------- pending until its TurnFed

fn feed_refused(turn: u64, of: &[&str]) -> RunEvent {
    RunEvent::FeedRefused(runs::FeedRefused {
        turn,
        message_ids: ids(of),
        held_lost: false,
    })
}

fn pending_ids(pending: &Deliveries) -> Vec<String> {
    pending
        .pending(&session(1).1)
        .into_iter()
        .map(|message| message.message_id)
        .collect()
}

/// A turn queued carries a message to nobody until the run's `TurnFed` names it: a terminal turn no client feeds stays visibly pending, and a refused feed makes it pending again.
#[test]
fn a_queued_turn_leaves_its_message_pending_until_the_turn_is_fed() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = buffered(&[&m1], vec![queued(&["m1"])]);
    assert_eq!(pending_ids(&pending), ["m1"]);
    assert_eq!(
        pending.messages.owed(),
        vec![(session(1).1, vec![m1.clone()])]
    );
    pending
        .project(&on_run_events(1, 1, 2, vec![fed(1, &["m1"])]))
        .unwrap();
    assert!(pending_ids(&pending).is_empty(), "fed");
    assert!(pending.messages.owed().is_empty());
    pending
        .project(&on_run_events(1, 1, 3, vec![feed_refused(1, &["m1"])]))
        .unwrap();
    assert_eq!(pending_ids(&pending), ["m1"], "refused by the engine");
    pending
        .project(&on_run_events(1, 1, 4, vec![fed(1, &["m1"])]))
        .unwrap();
    assert!(pending_ids(&pending).is_empty(), "offered again and fed");
}

/// A steer queued behind the turn in flight is pending until its own `TurnFed`, though the head turn was fed.
#[test]
fn a_queued_steer_is_pending_until_its_own_fed_record() {
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let mut pending = buffered(
        &[&m1, &m2],
        vec![queued(&["m1"]), fed(1, &["m1"]), queued_steer(&["m2"])],
    );
    assert_eq!(pending_ids(&pending), ["m2"]);
    pending
        .project(&on_run_events(1, 1, 4, vec![fed(3, &["m2"])]))
        .unwrap();
    assert!(pending_ids(&pending).is_empty());
}

/// A message no turn was queued for (a refused turn) is pending, and the engine's own start of a turn naming it settles it as a fed record does.
#[test]
fn a_started_turn_settles_what_a_refused_turn_leaves_pending() {
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let started = RunEvent::TurnStartedRecorded(runs::TurnStartedRecorded {
        turn: 1,
        message_ids: ids(&["m2"]),
    });
    let pending = buffered(&[&m1, &m2], vec![queued(&["m2"]), started]);
    assert_eq!(pending_ids(&pending), ["m1"]);
}

/// A fed record folded before the message it names still settles it when the message arrives, as streams are caught up in no order.
#[test]
fn a_fed_record_folded_before_its_message_still_settles_it() {
    let m1 = message("m1", Delivery::Wake);
    let mut pending = Deliveries::new();
    pending
        .project(&on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"]), fed(1, &["m1"])],
        ))
        .unwrap();
    pending.project(&on_session(1, 0, vec![sent(&m1)])).unwrap();
    assert!(pending_ids(&pending).is_empty());
}

// ------------------------------------------------- the messages kept in their projection

use std::sync::Arc;

use projection_ports::MemoryProjection;

fn projection() -> Arc<MemoryProjection> {
    Arc::new(MemoryProjection::new(
        <Deliveries as held_projection::Model>::SHAPE
            .expect("the pending messages keep a projection"),
    ))
}

/// The messages started over `store`: what a daemon start does.
fn started(store: &Arc<MemoryProjection>) -> DeliveryModel {
    DeliveryModel::stored(None, store.clone()).unwrap()
}

/// `book` handed to the projector, as the kernel or a catch-up hands it.
fn hand(model: &DeliveryModel, book: EventBook) {
    ready(model.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap();
}

fn undelivered_ids(model: &DeliveryModel, n: u8) -> Vec<String> {
    model
        .undelivered(&session(n).1)
        .unwrap()
        .into_iter()
        .map(|message| message.message_id)
        .collect()
}

fn in_memory_ids(model: &DeliveryModel, n: u8) -> Vec<String> {
    model
        .delivery()
        .pending(&session(n).1)
        .into_iter()
        .map(|message| message.message_id)
        .collect()
}

/// A restart restores the messages from the projection and refolds nothing: the session stream
/// handed again from 0 (the catch-up's first book after a restart) adds no message twice, which
/// a refold of a fresh model would.
#[test]
fn test_a_restart_does_not_refold_the_messages_from_0() {
    let store = projection();
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    let book = on_session(1, 0, vec![sent(&m1), sent(&m2)]);
    hand(&started(&store), book.clone());

    let model = started(&store);
    assert_eq!(
        model.delivery().pending(&session(1).1),
        vec![m1.clone(), m2.clone()]
    );
    hand(&model, book);
    assert_eq!(
        model.delivery().pending(&session(1).1),
        vec![m1, m2],
        "handed again, each message once"
    );
}

/// Turn prep asks the projection which messages a session was sent and no run has fed (startup
/// is also a turn prep): the answer is the in-memory model's, before and after a restart, in the
/// order sent, with each message's text, delivery and sender.
#[test]
fn test_the_undelivered_messages_are_queried_at_turn_prep_and_at_startup() {
    let store = projection();
    let (m1, m2, m3) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
        message("m3", Delivery::Urgent),
    );
    let live = started(&store);
    hand(
        &live,
        on_session(1, 0, vec![sent(&m1), sent(&m2), sent(&m3)]),
    );
    hand(&live, on_run(1, 1, 0, &[&["m2"]]));
    assert_eq!(undelivered_ids(&live, 1), ["m1", "m3"]);
    assert_eq!(undelivered_ids(&live, 1), in_memory_ids(&live, 1));
    assert_eq!(
        live.undelivered(&session(1).1).unwrap(),
        vec![m1.clone(), m3.clone()]
    );
    drop(live);

    let restarted = started(&store);
    assert_eq!(restarted.undelivered(&session(1).1).unwrap(), vec![m1, m3]);
    assert_eq!(in_memory_ids(&restarted, 1), ["m1", "m3"]);
    assert!(restarted.undelivered(&session(2).1).unwrap().is_empty());
}

/// A run's fed record folded before the message it names (streams are caught up in no order)
/// still settles it when the message arrives, across a restart between the two.
#[test]
fn test_a_fed_record_kept_across_a_restart_settles_a_message_that_arrives_later() {
    let store = projection();
    let m1 = message("m1", Delivery::Wake);
    hand(
        &started(&store),
        on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"]), fed(1, &["m1"])],
        ),
    );
    let restarted = started(&store);
    hand(&restarted, on_session(1, 0, vec![sent(&m1)]));
    assert!(undelivered_ids(&restarted, 1).is_empty());
    assert!(restarted.delivery().sent(&session(1).1, "m1").is_some());
}

/// A closed session has nothing undelivered, and a run that ended owing messages makes them
/// undelivered again, each as a restarted model has it.
#[test]
fn test_a_closed_session_owes_nothing_and_a_run_end_owes_its_unfinished_again() {
    let store = projection();
    let (m1, m2) = (message("m1", Delivery::Wake), message("m2", Delivery::Wake));
    let live = started(&store);
    hand(&live, on_session(1, 0, vec![sent(&m1)]));
    hand(&live, on_session(2, 0, vec![sent(&m2)]));
    hand(
        &live,
        on_run_events(
            2,
            1,
            0,
            vec![enqueued(2, 1), queued(&["m2"]), fed(1, &["m2"])],
        ),
    );
    assert!(undelivered_ids(&live, 2).is_empty());
    hand(&live, on_run_events(2, 1, 3, vec![ended_owing(&["m2"])]));
    assert_eq!(undelivered_ids(&live, 2), ["m2"]);
    hand(
        &live,
        on_session(
            1,
            1,
            vec![SessionEvent::SessionClosed(SessionClosed::default())],
        ),
    );
    drop(live);

    let restarted = started(&store);
    assert!(undelivered_ids(&restarted, 1).is_empty(), "closed");
    assert_eq!(
        undelivered_ids(&restarted, 2),
        ["m2"],
        "owed again by the run's end"
    );
    assert_eq!(
        restarted
            .delivery()
            .messages
            .owed()
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>(),
        vec![session(2).1]
    );
}

/// What a restarted model answers is what a fold from 0 answers: pending, owed and sent, over a
/// mix of sends, deliveries, feeds, a reopen and a refusal.
#[test]
fn test_a_restored_model_answers_as_a_refold_from_0_does() {
    let store = projection();
    let ms: Vec<PendingMessage> = (1..=5)
        .map(|n| message(&format!("m{n}"), Delivery::Wake))
        .collect();
    let session_events = vec![
        sent(&ms[0]),
        sent(&ms[1]),
        sent(&ms[2]),
        sent(&ms[3]),
        SessionEvent::SessionClosed(SessionClosed::default()),
        SessionEvent::SessionReopened(SessionReopened::default()),
        sent(&ms[4]),
    ];
    let run_events = vec![
        enqueued(1, 1),
        queued(&["m2"]),
        fed(1, &["m2"]),
        queued(&["m3"]),
        fed(3, &["m3"]),
        RunEvent::FeedRefused(runs::FeedRefused {
            turn: 3,
            message_ids: ids(&["m3"]),
            held_lost: false,
        }),
    ];
    let live = started(&store);
    for (at, event) in session_events.iter().cloned().enumerate() {
        hand(&live, on_session(1, at as u64, vec![event]));
    }
    for (at, event) in run_events.iter().cloned().enumerate() {
        hand(&live, on_run_events(1, 1, at as u64, vec![event]));
    }
    drop(live);

    let mut refolded = Deliveries::new();
    refolded.project(&on_session(1, 0, session_events)).unwrap();
    refolded
        .project(&on_run_events(1, 1, 0, run_events))
        .unwrap();
    let restored = started(&store);
    let name = session(1).1;
    assert_eq!(restored.delivery().pending(&name), refolded.pending(&name));
    assert_eq!(
        restored.delivery().messages.owed(),
        refolded.messages.owed()
    );
    for id in ["m1", "m2", "m3", "m4", "m5"] {
        assert_eq!(
            restored.delivery().sent(&name, id),
            refolded.sent(&name, id),
            "{id}"
        );
    }
    assert_eq!(
        restored.undelivered(&name).unwrap(),
        refolded.pending(&name)
    );
}

/// A purged session's tombstone deletes its messages from the projection; nothing is restored.
#[test]
fn test_a_purged_session_is_forgotten_by_the_projection() {
    let store = projection();
    let m1 = message("m1", Delivery::Wake);
    let live = started(&store);
    hand(&live, on_session(1, 0, vec![sent(&m1)]));
    let mut closed = on_session(1, 1, vec![]);
    closed.pages.push(page(1, Any::default()));
    closed.pages[0] = angzarr_embedded::angzarr_ports::tombstone::page(1);
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(2));
    hand(&live, closed);
    assert!(live.undelivered(&session(1).1).unwrap().is_empty());
    let restarted = started(&store);
    assert!(restarted.delivery().sent(&session(1).1, "m1").is_none());
    assert!(restarted.delivery().messages.owed().is_empty());
}

/// The catch-up of stored messages resumes from the stored marks of both streams it folds.
#[test]
fn test_the_catch_up_resumes_from_the_stored_marks_of_both_streams() {
    let store = projection();
    let live = started(&store);
    hand(
        &live,
        on_session(1, 0, vec![sent(&message("m1", Delivery::Wake))]),
    );
    hand(&live, on_run(1, 1, 0, &[&["m1"]]));
    let positions = started(&store)
        .positions()
        .expect("stored messages have positions");
    let mut next: Vec<(String, u64)> = ready(positions.marks("delivery"))
        .unwrap()
        .into_iter()
        .map(|(cover, next)| (cover.aggregate, next))
        .collect();
    next.sort();
    assert_eq!(
        next,
        vec![(RUN_DOMAIN.to_string(), 3), (SESSION_DOMAIN.to_string(), 1)]
    );
}

// ------------------------------------------------- one model for both families (U4b)

/// The events of one shared script: session 1 is sent `m1` (a wake) and `m2` (a steer); its first
/// run is enqueued, queues a turn for each, feeds the first, has the engine refuse the second, and
/// ends owing it again. Each step is the books it hands.
fn script() -> Vec<Vec<EventBook>> {
    let m1 = message("m1", Delivery::Wake);
    let m2 = message("m2", Delivery::Steer);
    vec![
        vec![on_session(1, 0, vec![sent(&m1), sent(&m2)])],
        vec![on_run_events(
            1,
            1,
            0,
            vec![enqueued(1, 1), queued(&["m1"])],
        )],
        vec![on_run_events(1, 1, 2, vec![queued_steer(&["m2"])])],
        vec![on_run_events(1, 1, 3, vec![fed(1, &["m1"])])],
        vec![on_run_events(1, 1, 4, vec![feed_refused(2, &["m2"])])],
        vec![on_run_events(1, 1, 5, vec![ended_owing(&["m2"])])],
    ]
}

/// What the model answers of the script's session and run: the pending ids, the message ledger's
/// lookups, and the run's owed sequences with their held marks and counts, face and turn in flight.
#[derive(Debug, PartialEq)]
struct Answers {
    pending: Vec<String>,
    sent: Vec<bool>,
    owed: Vec<(u64, bool, u32)>,
    face: Option<runs::Face>,
    in_flight: Option<u64>,
}

fn answers(model: &Deliveries) -> Answers {
    let run = run_root(&session(1).1, 1);
    Answers {
        pending: model
            .pending(&session(1).1)
            .into_iter()
            .map(|m| m.message_id)
            .collect(),
        sent: ["m1", "m2", "m3"]
            .iter()
            .map(|id| model.has_sent(&session(1).1, id))
            .collect(),
        owed: model
            .owed(&run, 0)
            .into_iter()
            .map(|o| (o.sequence, o.held, o.attempts))
            .collect(),
        face: model.face(&run),
        in_flight: model.in_flight(&run),
    }
}

/// The merged model folds the shared script to the answers the two models it replaces gave
/// (pending-messages and run-feed, each answering its own half): at every step, the same
/// whether the pages arrive a book at a time, all of a stream at once, or the model was restored
/// from its rows between steps.
#[test]
fn the_merged_model_answers_a_shared_script_as_the_two_models_it_replaces() {
    let steps = script();
    // The two models' answers at each step, from their own tests' semantics.
    let expected = [
        // After the sends: both are pending; no run yet.
        (vec!["m1", "m2"], vec![], None, None),
        // The run queued m1 (sequence 1): still pending until fed.
        (
            vec!["m1", "m2"],
            vec![(1, false, 0)],
            Some(1),
            Some(runs::Face::Driven),
        ),
        // A steer queued at 2.
        (
            vec!["m1", "m2"],
            vec![(1, false, 0), (2, false, 0)],
            Some(1),
            Some(runs::Face::Driven),
        ),
        // m1 fed: its turn is owed no more, and it is no longer pending.
        (
            vec!["m2"],
            vec![(2, false, 0)],
            Some(1),
            Some(runs::Face::Driven),
        ),
        // The engine refused m2: owed again at its position, held, counted once.
        (
            vec!["m2"],
            vec![(2, true, 1)],
            Some(1),
            Some(runs::Face::Driven),
        ),
        // The run ended owing m2: the client is owed the end alone; m2 is pending for the next run.
        (
            vec!["m2"],
            vec![(5, false, 0)],
            Some(1),
            Some(runs::Face::Driven),
        ),
    ];
    // (a) a book at a time, as a catch-up hands them.
    let mut whole = Deliveries::new();
    // (b) restored from the model's rows after every step.
    let store = projection();
    for (at, step) in steps.iter().enumerate() {
        for book in step {
            whole.project(book).unwrap();
            hand(&started(&store), book.clone());
        }
        let restored = started(&store);
        let (pending, owed, in_flight, face) = &expected[at];
        let live = answers(&whole);
        assert_eq!(
            live.pending,
            pending.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
            "step {at}"
        );
        assert_eq!(&live.owed, owed, "step {at}");
        assert_eq!(&live.in_flight, in_flight, "step {at}");
        assert_eq!(&live.face, face, "step {at}");
        assert_eq!(
            answers(&restored.delivery()),
            live,
            "step {at}, restored from rows"
        );
    }
    // (c) each stream's pages in one book, the streams in the other order.
    let mut together = Deliveries::new();
    let (m1, m2) = (
        message("m1", Delivery::Wake),
        message("m2", Delivery::Steer),
    );
    together
        .project(&on_run_events(
            1,
            1,
            0,
            vec![
                enqueued(1, 1),
                queued(&["m1"]),
                queued_steer(&["m2"]),
                fed(1, &["m1"]),
                feed_refused(2, &["m2"]),
                ended_owing(&["m2"]),
            ],
        ))
        .unwrap();
    together
        .project(&on_session(1, 0, vec![sent(&m1), sent(&m2)]))
        .unwrap();
    assert_eq!(
        answers(&together),
        answers(&whole),
        "one book a stream, run first"
    );
}

/// The wake is the delivery rows': a run's capture events and a session's other events move the
/// model's position but not its rows' position; a queued turn and a sent message move both.
#[test]
fn only_a_changed_delivery_row_moves_the_rows_position() {
    let model = DeliveryModel::default();
    let (m1, run) = (message("m1", Delivery::Wake), 1);
    hand(&model, on_session(1, 0, vec![sent(&m1)]));
    let after_send = model.revision_position();
    assert!(
        after_send > 0,
        "a message that became readable wakes the feed"
    );
    hand(&model, on_run_events(1, run, 0, vec![enqueued(1, 1)]));
    let after_enqueue = model.revision_position();
    assert!(
        after_enqueue > after_send,
        "the enqueue gave the run its face"
    );
    hand(&model, on_run_events(1, run, 1, vec![queued(&["m1"])]));
    let after_queue = model.revision_position();
    assert!(after_queue > after_enqueue, "a turn queued is owed");

    // A capture event no row shows, and a session event that sent nothing.
    let position = model.position();
    hand(
        &model,
        on_run_events(
            1,
            run,
            2,
            vec![RunEvent::PromptSubmitted(runs::PromptSubmitted::default())],
        ),
    );
    hand(
        &model,
        on_session(
            1,
            1,
            vec![SessionEvent::SessionReopened(SessionReopened::default())],
        ),
    );
    assert!(model.position() > position, "the folds happened");
    assert_eq!(
        model.revision_position(),
        after_queue,
        "no row of the delivery model changed, so no runner wakes"
    );
}

/// A restart resumes from the marks stored with the rows, on the session stream and the run
/// stream alike: one model's projection holds the position of both.
#[test]
fn a_restart_resumes_both_families_from_their_stored_positions() {
    let store = projection();
    let m1 = message("m1", Delivery::Wake);
    let live = started(&store);
    hand(&live, on_session(1, 0, vec![sent(&m1)]));
    hand(
        &live,
        on_run_events(1, 1, 0, vec![enqueued(1, 1), queued(&["m1"])]),
    );
    let positions = started(&store)
        .positions()
        .expect("a stored model has positions");
    let mut marks = ready(positions.marks("delivery")).unwrap();
    marks.sort_by_key(|mark| mark.1);
    assert_eq!(
        marks.iter().map(|mark| mark.1).collect::<Vec<_>>(),
        [1, 2],
        "the next sequence of the session stream and of the run stream"
    );
    let restarted = started(&store);
    assert_eq!(undelivered_ids(&restarted, 1), ["m1"]);
    assert_eq!(
        restarted
            .delivery()
            .owed(&run_root(&session(1).1, 1), 0)
            .len(),
        1
    );
}
