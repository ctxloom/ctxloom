//! The tree-viewers domain: who views a library tree, one stream per tree
//! rooted on the UUIDv5 of the tree's name. A viewer is a run, keyed
//! `(session, run)`, with the paths it loaded. Policies open and close views
//! at least once and possibly out of order, so the aggregate is idempotent:
//! a re-open changes nothing, and a close is remembered, so an open that
//! arrives after it is ignored. An announcement records exactly the viewers
//! whose loaded paths a change touches. Snapshotted: the anchor holds the
//! viewer set and the closed keys.

#[allow(dead_code)]
mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.tree_viewers.v1.domain.rs"
    ));
}
mod aggregate;
mod state;

/// The tree-viewers aggregate's commands, one variant per command type.
pub type TreeViewersCommand = TreeViewersStateCommand;
/// The tree-viewers aggregate's events, one variant per event type.
pub type TreeViewersEvent = TreeViewersStateEvent;

pub use aggregate::TreeViewersAggregate;
pub use generated::*;
pub use state::{tree_viewers_root, TreeViewers, TREE_VIEWERS_DOMAIN};
