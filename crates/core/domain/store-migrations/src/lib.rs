//! The store-migration domain (owner ruling 2026-12-05): one stream per
//! migration name, holding the one fact that the migration was applied. It is
//! a FACT (`RecordMigrationApplied`, keyed `migration:<name>`), never refused:
//! the aggregate records it once, and a resend is a DUPLICATE. A migration
//! records its own keyed facts first and this marker last, so one that died
//! halfway runs again (its facts come back DUPLICATE) and one that finished is
//! found by its stream.

#[allow(dead_code)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.v1.domain.rs"));
}
mod aggregate;
mod name;

/// The aggregate's events, one variant per event type.
pub type MigrationEvent = StoreMigrationStateEvent;

pub use aggregate::StoreMigrationAggregate;
pub use generated::*;
pub use name::{
    store_migration_key, store_migration_root, AGENT_LAUNCH_MIGRATION, FEED_BUFFER_MIGRATION,
    STORE_MIGRATION_DOMAIN,
};
