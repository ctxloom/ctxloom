//! The distill-run stream through the kernel (`Harness`): the launch handed is
//! recorded once, and a resend of it nothing.

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#![allow(
    clippy::result_large_err,
    reason = "the generated `Failed` a decision answers is not ours to box"
)]

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{Any, Handled, Kernel, OnRetryable, Payload, ReferenceBookExt, Registry};

use crate::{
    distill_run_key, distill_run_root, DistillEvent, DistillRunAggregate, RecordDistillHanded,
    DISTILL_RUN_DOMAIN,
};

/// The distill-run aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::DistillRun<DistillRunAggregate>;

fn harness(request_id: &str) -> Harness<Adapter> {
    let mut registry = Registry::new();
    crate::register_distill_run(&mut registry, DistillRunAggregate::default).unwrap();
    let cover = Cover {
        aggregate: DISTILL_RUN_DOMAIN.to_string(),
        root: Some(distill_run_root(request_id)),
        edition: None,
    };
    Harness::new(registry, cover).with_samples(Samples::starting_at(100))
}

fn book(request_id: &str, key: &str) -> ReferenceBook {
    ReferenceBook::fact(
        Cover {
            aggregate: DISTILL_RUN_DOMAIN.to_string(),
            root: Some(distill_run_root(request_id)),
            edition: None,
        },
        Any::from_msg(&RecordDistillHanded {}.to_wire()).unwrap(),
        FactOrigin {
            external_id: key.to_string(),
            description: String::new(),
        },
    )
}

/// `book` recorded through the kernel at `at`'s next sample.
fn record(harness: &Harness<Adapter>, at: &mut Samples, book: ReferenceBook) -> Handled {
    let sampled = at.next_sample();
    let kernel = Kernel::new(harness.registry()).on_retryable(OnRetryable {
        max_retries: 0,
        ..OnRetryable::default()
    });
    block_on_ready(kernel.record::<Adapter, _>(harness.store(), book, &sampled))
        .expect("a fact is never refused")
}

/// The idempotency key and root derive from the request id, so distinct requests never
/// share a stream.
#[test]
fn the_key_names_the_request() {
    assert_eq!(distill_run_key("r-1"), "distill-run:r-1");
    assert_ne!(distill_run_root("r-1"), distill_run_root("r-2"));
}

/// The first handed fact for a request records DistillHanded, and a resend under the
/// same key is a DUPLICATE.
#[test]
fn a_distill_handed_is_recorded_once_per_request() {
    let harness = harness("r-1");
    let mut at = Samples::starting_at(100);
    let key = distill_run_key("r-1");
    assert!(matches!(
        record(&harness, &mut at, book("r-1", &key)),
        Handled::Applied(_)
    ));
    let events: Vec<DistillEvent> = harness
        .pages()
        .iter()
        .map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                DistillEvent::from_any(event).unwrap()
            }
            other => panic!("not a domain event: {other:?}"),
        })
        .collect();
    assert!(
        matches!(events.as_slice(), [DistillEvent::DistillHanded(_)]),
        "{events:?}"
    );
    assert!(harness.state().handed());
    let again = record(&harness, &mut at, book("r-1", &key));
    assert!(
        matches!(again, angzarr_embedded::Handled::Duplicate(..)),
        "a resend is a DUPLICATE"
    );
}

/// Restoring from a snapshot yields the same handed state the fold produced, and a
/// fresh aggregate snapshots as not handed.
#[test]
fn a_distill_restored_from_its_snapshot_is_handed_as_the_fold_made_it() {
    use crate::domain::DistillRun as _;
    let harness = harness("r-1");
    let mut at = Samples::starting_at(100);
    record(&harness, &mut at, book("r-1", &distill_run_key("r-1")));
    let folded = harness.state();
    assert!(folded.handed());
    let mut restored = DistillRunAggregate::default();
    restored.restore(folded.0.snapshot().unwrap()).unwrap();
    assert!(restored.handed());
    assert!(!DistillRunAggregate::default().snapshot().unwrap().handed);
}
