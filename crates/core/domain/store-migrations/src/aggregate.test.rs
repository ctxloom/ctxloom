//! The store-migration stream through the kernel (`Harness`): a migration
//! applied is recorded once, and a resend of it nothing.

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, Registry};

use crate::{
    store_migration_key, store_migration_root, MigrationEvent, RecordMigrationApplied,
    StoreMigrationAggregate, FEED_BUFFER_MIGRATION, STORE_MIGRATION_DOMAIN,
};

fn cover(name: &str) -> Cover {
    Cover {
        domain: STORE_MIGRATION_DOMAIN.to_string(),
        root: Some(store_migration_root(name)),
        edition: None,
    }
}

fn harness(name: &str) -> Harness<StoreMigrationAggregate> {
    let mut registry = Registry::new();
    registry
        .aggregate::<StoreMigrationAggregate>(StoreMigrationAggregate::default)
        .unwrap();
    Harness::new(registry, cover(name)).with_samples(Samples::starting_at(100))
}

fn book(name: &str) -> CommandBook {
    let fact = RecordMigrationApplied {
        name: name.to_string(),
    };
    CommandBook {
        cover: Some(cover(name)),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                origin: Some(FactOrigin {
                    external_id: store_migration_key(name),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

/// A migration's fact key is its name under the `migration:` prefix, and each
/// name gets its own stream root.
#[test]
fn the_key_and_the_root_name_the_migration() {
    assert_eq!(
        store_migration_key(FEED_BUFFER_MIGRATION),
        "migration:feed-buffer"
    );
    assert_ne!(store_migration_root("a"), store_migration_root("b"));
}

/// Recording a migration applied emits one event and marks it applied; a resend
/// of the same fact is a DUPLICATE and records nothing.
#[test]
fn a_migration_applied_is_recorded_once_per_name() {
    let mut harness = harness("feed-buffer");
    let events = harness.when_book(book("feed-buffer")).events();
    let [MigrationEvent::MigrationApplied(applied)] = events.as_slice() else {
        panic!("one MigrationApplied, got {events:?}");
    };
    assert_eq!(applied.name, "feed-buffer");
    assert!(harness.state().applied());
    let again = harness.when_book(book("feed-buffer")).handled().unwrap();
    assert!(
        matches!(again, angzarr_embedded::Handled::Duplicate(..)),
        "a resend is a DUPLICATE"
    );
}

/// A snapshot round-trips the applied flag, and a fresh aggregate's snapshot
/// says not applied.
#[test]
fn a_migration_restored_from_its_snapshot_is_applied_as_the_fold_made_it() {
    use angzarr_embedded::markup::Snapshots;
    let mut harness = harness("feed-buffer");
    harness.when_book(book("feed-buffer")).events();
    let folded = harness.state();
    assert!(folded.applied());
    let mut restored = StoreMigrationAggregate::default();
    restored.restore(folded.snapshot().unwrap()).unwrap();
    assert!(restored.applied());
    assert!(
        !StoreMigrationAggregate::default()
            .snapshot()
            .unwrap()
            .applied
    );
}
