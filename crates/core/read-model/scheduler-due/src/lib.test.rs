//! The due model on the projector port, caught up: each command runs through
//! angzarr-embedded's kernel over angzarr-ports' in-memory store, and a
//! model kept across commands catches up after each of them; a fresh model
//! catches up from the store, as another process's does.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{
    event_page, CommandBook, Cover, EventBook, EventMeta, EventPage, FactOrigin, ReferenceBook,
    Uuid,
};
use angzarr_embedded::{
    Any, CatchUp, CommandBookExt, EventStore, Kernel, OnRetryable, Payload, Purge,
    ReferenceBookExt, Registry, Sampled, StreamRef, Timestamp,
};
use scheduler::{
    alarm_external_id, stream_for, AlarmArmed, AlarmFired, ArmAlarm, CancelAlarm, RecordAlarmDue,
    SchedulerAggregate, SchedulerEvent, Stream, SCHEDULER_DOMAIN,
};

use crate::{catch_up, Due, DueAlarm, DueModel, ReadsDue};

type Model = CatchUp<DueModel>;

/// The scheduler aggregate as the kernel runs it: its generated adapter.
type Adapter = scheduler::adapters::Scheduler<SchedulerAggregate>;

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn target(id: u8) -> Stream {
    Stream {
        domain: "toy".to_string(),
        root: vec![id; 16],
        edition: None,
    }
}

fn cover(target: &Stream) -> Cover {
    Cover {
        aggregate: SCHEDULER_DOMAIN.to_string(),
        root: Some(stream_for(target)),
        edition: None,
    }
}

struct Project {
    store: MemoryStore,
    registry: Registry,
    seconds: i64,
}

impl Project {
    fn new() -> Project {
        let mut registry = Registry::new();
        scheduler::register_scheduler(&mut registry, SchedulerAggregate::default).unwrap();
        Project {
            store: MemoryStore::new(),
            registry,
            seconds: 100,
        }
    }

    fn sampled(&mut self) -> Sampled {
        self.seconds += 1;
        Sampled {
            now: at(self.seconds),
            command_id: Uuid::from_bytes([self.seconds as u8; 16]),
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn run(&mut self, model: &mut Model, book: CommandBook) {
        let sampled = self.sampled();
        ready(
            Kernel::new(&self.registry)
                .on_retryable(OnRetryable {
                    max_retries: 0,
                    ..OnRetryable::default()
                })
                .handle::<Adapter, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
        self.catch_up(model);
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn record(&mut self, model: &mut Model, book: ReferenceBook) {
        let sampled = self.sampled();
        ready(
            Kernel::new(&self.registry)
                .on_retryable(OnRetryable {
                    max_retries: 0,
                    ..OnRetryable::default()
                })
                .record::<Adapter, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
        self.catch_up(model);
    }

    fn arm(&mut self, model: &mut Model, target_id: u8, alarm_id: &str, seconds: i64) {
        let target = target(target_id);
        let cmd = ArmAlarm {
            target: target.clone(),
            alarm_id: alarm_id.to_string(),
            at: at(seconds),
        };
        self.run(model, command(cover(&target), cmd));
    }

    fn cancel(&mut self, model: &mut Model, target_id: u8, alarm_id: &str) {
        let cmd = CancelAlarm {
            alarm_id: alarm_id.to_string(),
        };
        self.run(model, command(cover(&target(target_id)), cmd));
    }

    fn fire(&mut self, model: &mut Model, target_id: u8, alarm_id: &str, seconds: i64) {
        let target = target(target_id);
        let due = RecordAlarmDue {
            alarm_id: alarm_id.to_string(),
            at: at(seconds),
        };
        let id = alarm_external_id(&target, alarm_id, &at(seconds));
        self.record(model, fact(cover(&target), due, &id));
    }

    fn catch_up(&self, model: &mut Model) {
        let caught = ready(model.step(&self.store, self.registry.catalog())).unwrap();
        assert!(caught.failures().is_empty(), "{:?}", caught.failures());
    }

    fn rebuilt(&self) -> Model {
        let mut model = catch_up();
        self.catch_up(&mut model);
        model
    }
}

fn command(cover: Cover, message: impl DomainMessage) -> CommandBook {
    CommandBook::command(cover, Any::from_msg(&message.to_wire()).unwrap())
}

fn fact(cover: Cover, message: impl DomainMessage, external_id: &str) -> ReferenceBook {
    ReferenceBook::fact(
        cover,
        Any::from_msg(&message.to_wire()).unwrap(),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// The alarms due at `now`, as (target id, alarm id, seconds).
fn due(model: &Model, now: i64) -> Vec<(u8, String, i64)> {
    model
        .projector()
        .due()
        .due_at_or_before(&at(now))
        .into_iter()
        .map(|a| (a.target.root[0], a.alarm_id, a.at.seconds))
        .collect()
}

/// The due list holds the armed alarms whose instant is at or before now, ordered by instant, and an alarm is due exactly at its instant.
#[test]
fn due_lists_armed_alarms_at_or_before_now_in_at_order() {
    let mut p = Project::new();
    let mut m = catch_up();
    p.arm(&mut m, 2, "b", 30);
    p.arm(&mut m, 1, "late", 99);
    p.arm(&mut m, 1, "z", 20);
    p.arm(&mut m, 1, "a", 20);
    p.arm(&mut m, 3, "c", 10);
    assert_eq!(
        due(&m, 30),
        vec![
            (3, "c".to_string(), 10),
            (1, "a".to_string(), 20),
            (1, "z".to_string(), 20),
            (2, "b".to_string(), 30),
        ]
    );
    assert_eq!(due(&m, 9), vec![]);
    assert_eq!(due(&m, 10).len(), 1, "an alarm is due AT its instant");
}

/// Alarms due at the same instant are ordered by target and then alarm id, so the order is deterministic.
#[test]
fn due_breaks_an_instant_tie_by_target_text_then_alarm_id() {
    let mut p = Project::new();
    let mut m = catch_up();
    p.arm(&mut m, 2, "a", 10);
    p.arm(&mut m, 1, "b", 10);
    p.arm(&mut m, 1, "a", 10);
    let order: Vec<(u8, String)> = due(&m, 10).into_iter().map(|(t, a, _)| (t, a)).collect();
    assert_eq!(
        order,
        vec![
            (1, "a".to_string()),
            (1, "b".to_string()),
            (2, "a".to_string())
        ]
    );
}

/// A cancelled alarm, one whose instant was reached and fired, and an old instant of a re-armed alarm are no longer due at their old time; a re-armed alarm is due at its new one.
#[test]
fn due_forgets_cancelled_reached_and_moved_instants() {
    let mut p = Project::new();
    let mut m = catch_up();
    p.arm(&mut m, 1, "cancelled", 10);
    p.arm(&mut m, 1, "reached", 10);
    p.arm(&mut m, 1, "moved", 10);
    p.arm(&mut m, 1, "kept", 10);
    p.cancel(&mut m, 1, "cancelled");
    p.fire(&mut m, 1, "reached", 10);
    p.arm(&mut m, 1, "moved", 50);
    assert_eq!(
        due(&m, 10),
        vec![(1, "kept".to_string(), 10)],
        "only the kept one is due at 10"
    );
    assert_eq!(
        due(&m, 50),
        vec![(1, "kept".to_string(), 10), (1, "moved".to_string(), 50)]
    );
}

/// The next wake-up is the earliest armed instant strictly after now, and none when nothing later is armed.
#[test]
fn due_next_after_is_the_earliest_future_at() {
    let mut p = Project::new();
    let mut m = catch_up();
    assert_eq!(m.projector().due().next_after(&at(0)), None);
    p.arm(&mut m, 1, "a", 40);
    p.arm(&mut m, 2, "b", 20);
    p.arm(&mut m, 3, "c", 10);
    let next = |now: i64| m.projector().due().next_after(&at(now)).map(|t| t.seconds);
    assert_eq!(next(0), Some(10));
    assert_eq!(next(10), Some(20), "an instant reached is not 'next'");
    assert_eq!(next(25), Some(40));
    assert_eq!(next(40), None);
}

/// A model rebuilt from the store, as another process's would be, holds exactly what a model kept across commands does.
#[test]
fn a_fresh_model_rebuilt_from_the_store_holds_what_a_kept_one_does() {
    let mut p = Project::new();
    let mut kept = catch_up();
    p.arm(&mut kept, 1, "a", 10);
    p.arm(&mut kept, 1, "b", 20);
    p.fire(&mut kept, 1, "a", 10);
    p.arm(&mut kept, 2, "c", 5);
    let fresh = p.rebuilt();
    assert_eq!(due(&fresh, 100), due(&kept, 100));
    assert_eq!(due(&fresh, 100).len(), 2);
}

/// Purging an alarm's stream drops its alarms from the model and leaves other streams' alone.
#[test]
fn a_purged_stream_leaves_the_model() {
    let mut p = Project::new();
    let mut m = catch_up();
    p.arm(&mut m, 1, "a", 10);
    p.arm(&mut m, 2, "b", 10);
    let purged = cover(&target(1));
    let stream = StreamRef::try_from(&purged).unwrap();
    let head = ready(EventStore::head(&p.store, stream)).unwrap();
    ready(Purge::purge(&p.store, stream, head.next_sequence)).unwrap();
    p.catch_up(&mut m);
    assert_eq!(due(&m, 10), vec![(2, "b".to_string(), 10)]);
}

/// A due alarm keeps the correlation id of the event that armed it, so what fires it can be traced back.
#[test]
fn due_keeps_the_correlation_of_the_arming_event() {
    let mut p = Project::new();
    let mut m = catch_up();
    p.arm(&mut m, 1, "a", 10);
    let mut alarms = m.projector().due().due_at_or_before(&at(10));
    let alarm: DueAlarm = alarms.remove(0);
    // The kernel sets an uncorrelated command's correlation to its command id.
    assert_eq!(alarm.correlation, Some(Uuid::from_bytes([101; 16])));
    assert_eq!(alarm.target, target(1));
}

fn page(sequence: u64, event: SchedulerEvent, correlation: u8) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(event.to_any())),
        meta: Some(EventMeta {
            correlation_id: Some(Uuid::from_bytes([correlation; 16])),
            ..EventMeta::default()
        }),
    }
}

fn book(pages: Vec<EventPage>, next: u64) -> EventBook {
    EventBook {
        cover: Some(cover(&target(1))),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

fn armed(alarm_id: &str, seconds: i64) -> SchedulerEvent {
    AlarmArmed {
        target: target(1),
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    }
    .into()
}

/// A tombstone closes the stream, dropping the alarms folded before it, and what follows starts the stream afresh.
#[test]
fn a_tombstone_closes_the_stream_and_what_follows_starts_it_afresh() {
    let mut due = Due::new();
    due.project(&book(vec![page(0, armed("old", 10), 1)], 1))
        .unwrap();
    due.project(&book(
        vec![
            angzarr_embedded::angzarr_ports::tombstone::page(1),
            page(2, armed("new", 20), 2),
        ],
        3,
    ))
    .unwrap();
    let alarms = due.due_at_or_before(&at(100));
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].alarm_id, "new");
}

/// A later book of the same stream adds to what the model already holds of it.
#[test]
fn a_later_book_adds_to_the_stream() {
    let mut due = Due::new();
    due.project(&book(vec![page(0, armed("a", 10), 1)], 1))
        .unwrap();
    due.project(&book(vec![page(1, armed("b", 20), 2)], 2))
        .unwrap();
    assert_eq!(due.due_at_or_before(&at(100)).len(), 2);
}

/// A tombstone forgets the stream, but an empty book changes nothing: nothing new is not gone.
#[test]
fn a_tombstone_forgets_the_stream_and_an_empty_book_does_not() {
    let mut due = Due::new();
    due.project(&book(vec![page(0, armed("a", 10), 1)], 1))
        .unwrap();
    due.project(&book(vec![], 1)).unwrap();
    assert_eq!(
        due.due_at_or_before(&at(100)).len(),
        1,
        "nothing new is not gone"
    );
    due.project(&book(
        vec![angzarr_embedded::angzarr_ports::tombstone::page(1)],
        2,
    ))
    .unwrap();
    assert_eq!(due.due_at_or_before(&at(100)).len(), 0);
}

/// A fired event removes the alarm it names from the due list.
#[test]
fn a_firing_removes_the_alarm_it_names() {
    let mut due = Due::new();
    let fired = AlarmFired {
        target: target(1),
        alarm_id: "a".to_string(),
        at: at(10),
    };
    due.project(&book(
        vec![page(0, armed("a", 10), 1), page(1, fired.into(), 1)],
        2,
    ))
    .unwrap();
    assert!(due.due_at_or_before(&at(100)).is_empty());
}

/// A framework meta-event on a scheduler stream is not a scheduler event: it is not folded and is not the projector's bug.
#[test]
fn a_meta_event_is_not_folded() {
    let mut due = Due::new();
    let meta = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: Some(event_page::Body::MetaEvent(
            angzarr_embedded::v1::MetaEvent::default(),
        )),
        meta: None,
    };
    due.project(&book(vec![meta], 1)).unwrap();
    assert!(due.due_at_or_before(&at(100)).is_empty());
}

/// The due model is registered under the name `scheduler-due`.
#[test]
fn the_model_is_named_and_reads_the_scheduler_domain() {
    use angzarr_embedded::ProjectorHandler;
    assert_eq!(DueModel::default().name(), "scheduler-due");
    let _: Model = catch_up();
}

/// An event the scheduler cannot read is the projector's bug: dispatch fails with a coded error naming the offending type url.
#[test]
fn an_unreadable_event_fails_the_projector_with_a_code_and_the_type_url() {
    use angzarr_embedded::ProjectorHandler;
    let model = DueModel::default();
    let stranger = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: Some(event_page::Body::Event(Any {
            type_url: "/toy.v1.Stranger".to_string(),
            value: vec![].into(),
        })),
        meta: None,
    };
    let error = ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(vec![stranger], 1)),
    }))
    .unwrap_err();
    assert!(!error.code.is_empty());
    assert!(
        error.extras.values().any(|v| v.contains("toy.v1.Stranger")),
        "{:?}",
        error.extras
    );
}

/// A loop reading the model through `ReadsDue` sees the model as the projector folded it.
#[test]
fn the_model_reads_as_what_it_folded() {
    use angzarr_embedded::ProjectorHandler;
    let model = DueModel::default();
    ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(vec![page(0, armed("a", 100), 1)], 1)),
    }))
    .unwrap();
    let ids = ready(model.read_due(|due| {
        due.due_at_or_before(&at(100))
            .into_iter()
            .map(|alarm| alarm.alarm_id)
            .collect::<Vec<_>>()
    }));
    assert_eq!(ids, vec!["a".to_string()]);
}
