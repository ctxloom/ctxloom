use angzarr_embedded::markup::Policy;

use crate::{ArmsDeadline, DeliverToDummy};

/// A delivery policy is named from the invoking crate's package and type, so lifting
/// the scheduler does not rename it.
#[test]
fn delivery_name_is_the_consumers_package_and_type() {
    // From the INVOKING crate's package, not the scheduler's: it does not
    // change when the scheduler is lifted.
    assert_eq!(
        <DeliverToDummy as Policy>::NAME,
        "scheduler-fixture::DummyAggregate::alarms"
    );
    assert_ne!(
        <DeliverToDummy as Policy>::NAME,
        <ArmsDeadline as Policy>::NAME
    );
}

// The dummy's own rules, through the kernel: the scheduler's tests prove the
// path, these pin the dummy's re-check so a wrong dummy cannot hide behind it.
mod dummy {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::testing::{Harness, Samples};
    use angzarr_embedded::v1::{
        command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid,
    };
    use angzarr_embedded::{Any, Registry, Timestamp};
    use scheduler::RecordAlarmReached;

    use crate::{Close, DummyAggregate, DummyEvent, SetDeadline, DEADLINE_ALARM, DUMMY_DOMAIN};

    fn at(seconds: i64) -> Timestamp {
        Timestamp { seconds, nanos: 0 }
    }

    fn harness() -> Harness<DummyAggregate> {
        let mut registry = Registry::new();
        registry
            .aggregate::<DummyAggregate>(DummyAggregate::default)
            .unwrap();
        let cover = Cover {
            domain: DUMMY_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        };
        Harness::new(registry, cover).with_samples(Samples::starting_at(10))
    }

    fn reach(h: &mut Harness<DummyAggregate>, alarm_id: &str, seconds: i64, id: &str) -> usize {
        let fact = RecordAlarmReached {
            alarm_id: alarm_id.to_string(),
            at: at(seconds),
        };
        let book = CommandBook {
            cover: Some(h.cover().clone()),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                    origin: Some(FactOrigin {
                        external_id: id.to_string(),
                        description: String::new(),
                    }),
                })),

                ..CommandPage::default()
            }),
        };
        let before = h.pages().len();
        h.when_book(book).handled().unwrap();
        h.pages().len() - before
    }

    fn open(h: &mut Harness<DummyAggregate>, seconds: i64) {
        h.when(SetDeadline {
            deadline: at(seconds),
        })
        .events();
    }

    /// A reach of the dummy's open deadline alarm records DeadlinePassed once, and a
    /// later reach records nothing.
    #[test]
    fn a_matching_reach_is_recorded_once() {
        let mut h = harness();
        open(&mut h, 100);
        assert_eq!(reach(&mut h, DEADLINE_ALARM, 100, "a"), 1);
        assert_eq!(reach(&mut h, DEADLINE_ALARM, 100, "b"), 0, "passed already");
        let last = h.pages().pop().unwrap();
        assert!(matches!(
            <DummyEvent as angzarr_embedded::Payload>::from_any(crate::tests::event_any(&last)),
            Ok(DummyEvent::DeadlinePassed(p)) if p.at == at(100)
        ));
    }

    /// A reach is ignored when no deadline is set, the alarm id differs, the instant
    /// differs or the dummy is closed.
    #[test]
    fn a_reach_that_does_not_match_is_not_recorded() {
        let mut h = harness();
        assert_eq!(reach(&mut h, DEADLINE_ALARM, 100, "none-set"), 0);
        open(&mut h, 100);
        assert_eq!(reach(&mut h, "other", 100, "other-alarm"), 0);
        assert_eq!(reach(&mut h, DEADLINE_ALARM, 99, "other-instant"), 0);
        h.when(Close {}).events();
        assert_eq!(reach(&mut h, DEADLINE_ALARM, 100, "closed"), 0);
    }

    /// A snapshot restores the dummy whole (deadline, closed, passed), so its snapshot
    /// path cannot silently drop state.
    #[test]
    fn a_dummy_restored_from_its_snapshot_is_the_dummy_the_fold_made() {
        use angzarr_embedded::markup::Snapshots;
        for (close, reach_it) in [(false, false), (false, true), (true, false)] {
            let mut h = harness();
            open(&mut h, 100);
            if reach_it {
                reach(&mut h, DEADLINE_ALARM, 100, "a");
            }
            if close {
                h.when(Close {}).events();
            }
            let folded = h.state();
            let anchor = folded.snapshot().expect("a dummy offers a snapshot");
            let mut restored = DummyAggregate::default();
            restored.restore(anchor).unwrap();
            assert_eq!(
                (restored.deadline, restored.closed, restored.passed),
                (folded.deadline, folded.closed, folded.passed)
            );
            assert_eq!((restored.closed, restored.passed), (close, reach_it));
        }
        assert!(DummyAggregate::default()
            .snapshot()
            .unwrap()
            .deadline
            .is_none());
    }

    /// The dummy's state is the fold of its events: setting a deadline, reaching it and
    /// closing each show in the state.
    #[test]
    fn the_state_follows_the_events() {
        let mut h = harness();
        open(&mut h, 100);
        assert_eq!(h.state().deadline, Some(at(100)));
        assert!(!h.state().closed && !h.state().passed);
        reach(&mut h, DEADLINE_ALARM, 100, "a");
        assert!(h.state().passed);
        let mut h = harness();
        h.when(Close {}).events();
        assert!(h.state().closed);
    }
}

/// The domain event a page carries.
pub(crate) fn event_any(page: &angzarr_embedded::v1::EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}
