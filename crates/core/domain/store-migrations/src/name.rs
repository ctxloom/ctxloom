//! The stream's name, root and key.

/// The domain's name: its streams' `Cover.domain`.
pub const STORE_MIGRATION_DOMAIN: &str = "store-migration";

/// The migration that records `TurnFed` for every turn recorded before the
/// turn feed's buffer existed (rule 6).
pub const FEED_BUFFER_MIGRATION: &str = "feed-buffer";

/// The migration that records each child's own `AgentLaunched` from the
/// legacy `ChildLaunched` its owner's stream holds.
pub const AGENT_LAUNCH_MIGRATION: &str = "agent-launch";

/// The stream root of the migration `name`: the UUIDv5 of
/// `store-migration/<name>` in ctxloom's one namespace.
pub fn store_migration_root(name: &str) -> angzarr_embedded::v1::Uuid {
    angzarr_embedded::v1::Uuid::from_bytes(
        *sessions::root_of(&format!("store-migration/{name}")).as_bytes(),
    )
}

/// The external id of the fact that the migration `name` was applied:
/// `migration:<name>`.
pub fn store_migration_key(name: &str) -> String {
    format!("migration:{name}")
}
