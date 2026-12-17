//! The tree-viewers domain: who views a library tree, one stream per tree
//! rooted on the UUIDv5 of the tree's name. A viewer is a run, keyed
//! `(session, run)`, with the paths it loaded. Policies open and close views
//! at least once and possibly out of order, so the aggregate is idempotent:
//! a re-open changes nothing, and a close is remembered, so an open that
//! arrives after it is ignored. An announcement records exactly the viewers
//! whose loaded paths a change touches. Snapshotted: the anchor holds the
//! viewer set and the closed keys.

#[allow(dead_code)]
pub mod domain {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.tree_viewers.v1.domain.rs"
    ));
}
/// The aggregate's state, in the package of its own (`ctxloom.tree_viewers.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.tree_viewers.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_tree_viewers {
    pub use crate::TreeViewersAggregate as DefaultTreeViewers;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod state;

pub use aggregate::TreeViewersAggregate;
pub use domain::*;
pub use state::{tree_viewers_root, TreeViewers, TREE_VIEWERS_DOMAIN};
