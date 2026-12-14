// The dummy's own rules, through the kernel: the scheduler's tests prove the
// path, these pin the dummy's re-check so a wrong dummy cannot hide behind it.
mod dummy {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
    use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook, Uuid};
    use angzarr_embedded::{Any, Kernel, OnRetryable, ReferenceBookExt, Registry, Timestamp};

    use crate::{
        Close, DummyAggregate, DummyEvent, RecordDeadlineAlarmReached, SetDeadline, DEADLINE_ALARM,
        DUMMY_DOMAIN,
    };

    /// The dummy as the kernel runs it: its generated adapter.
    type Adapter = crate::adapters::Dummy<DummyAggregate>;

    fn at(seconds: i64) -> Timestamp {
        Timestamp { seconds, nanos: 0 }
    }

    fn harness() -> Harness<Adapter> {
        let mut registry = Registry::new();
        crate::register_dummy(&mut registry, DummyAggregate::default).unwrap();
        let cover = Cover {
            aggregate: DUMMY_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        };
        Harness::new(registry, cover).with_samples(Samples::starting_at(10))
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn reach(h: &mut Harness<Adapter>, alarm_id: &str, seconds: i64, id: &str) -> usize {
        let fact = RecordDeadlineAlarmReached {
            alarm_id: alarm_id.to_string(),
            at: at(seconds),
        };
        let book = ReferenceBook::fact(
            h.cover().clone(),
            Any::from_msg(&fact.to_wire()).unwrap(),
            FactOrigin {
                external_id: id.to_string(),
                description: String::new(),
            },
        );
        let before = h.pages().len();
        // One clock far after the harness's commands, so each fact is later than the last.
        let sampled = Samples::starting_at(1_000 + i64::try_from(before).unwrap()).next_sample();
        let kernel = Kernel::new(h.registry()).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        block_on_ready(kernel.record::<Adapter, _>(h.store(), book, &sampled))
            .expect("a fact is never refused");
        h.pages().len() - before
    }

    fn open(h: &mut Harness<Adapter>, seconds: i64) {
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
            let anchor =
                crate::domain::Dummy::snapshot(&folded.0).expect("a dummy offers a snapshot");
            let mut restored = DummyAggregate::default();
            crate::domain::Dummy::restore(&mut restored, anchor).unwrap();
            assert_eq!(
                (restored.deadline, restored.closed, restored.passed),
                (folded.deadline, folded.closed, folded.passed)
            );
            assert_eq!((restored.closed, restored.passed), (close, reach_it));
        }
        assert!(crate::domain::Dummy::snapshot(&DummyAggregate::default())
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
