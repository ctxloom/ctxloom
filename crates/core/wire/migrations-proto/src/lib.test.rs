//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

#[test]
fn every_message_is_in_the_migrations_package() {
    for url in [
        v1::RecordMigrationApplied::type_url(),
        v1::MigrationApplied::type_url(),
        v1::StoreMigrationState::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.migrations.v1."), "{url}");
    }
}
