//! The distill-run stream through the kernel (`Harness`): the launch handed is
//! recorded once, and a resend of it nothing.

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, Registry};

use crate::{
    distill_run_key, distill_run_root, DistillEvent, DistillRunAggregate, RecordDistillHanded,
    DISTILL_RUN_DOMAIN,
};

fn harness(request_id: &str) -> Harness<DistillRunAggregate> {
    let mut registry = Registry::new();
    registry
        .aggregate::<DistillRunAggregate>(DistillRunAggregate::default)
        .unwrap();
    let cover = Cover {
        domain: DISTILL_RUN_DOMAIN.to_string(),
        root: Some(distill_run_root(request_id)),
        edition: None,
    };
    Harness::new(registry, cover).with_samples(Samples::starting_at(100))
}

fn book(request_id: &str, key: &str) -> CommandBook {
    CommandBook {
        cover: Some(Cover {
            domain: DISTILL_RUN_DOMAIN.to_string(),
            root: Some(distill_run_root(request_id)),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&RecordDistillHanded {}.to_wire()).unwrap()),
                origin: Some(FactOrigin {
                    external_id: key.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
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
    let mut harness = harness("r-1");
    let key = distill_run_key("r-1");
    let events = harness.when_book(book("r-1", &key)).events();
    assert!(
        matches!(events.as_slice(), [DistillEvent::DistillHanded(_)]),
        "{events:?}"
    );
    assert!(harness.state().handed());
    let again = harness.when_book(book("r-1", &key)).handled().unwrap();
    assert!(
        matches!(again, angzarr_embedded::Handled::Duplicate(..)),
        "a resend is a DUPLICATE"
    );
}

/// Restoring from a snapshot yields the same handed state the fold produced, and a
/// fresh aggregate snapshots as not handed.
#[test]
fn a_distill_restored_from_its_snapshot_is_handed_as_the_fold_made_it() {
    use angzarr_embedded::markup::Snapshots;
    let mut harness = harness("r-1");
    harness
        .when_book(book("r-1", &distill_run_key("r-1")))
        .events();
    let folded = harness.state();
    assert!(folded.handed());
    let mut restored = DistillRunAggregate::default();
    restored.restore(folded.snapshot().unwrap()).unwrap();
    assert!(restored.handed());
    assert!(!DistillRunAggregate::default().snapshot().unwrap().handed);
}
