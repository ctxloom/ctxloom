//! A tree's viewers, folded from its events.

use std::collections::{BTreeMap, BTreeSet};

/// The tree-viewers domain's name: every viewers stream's `Cover.domain`.
pub const TREE_VIEWERS_DOMAIN: &str = "tree-viewers";

/// A viewer's key: `(session, run)`.
pub(crate) type Key = (String, String);

/// A tree's viewers as its stream holds them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeViewers {
    /// The tree's name.
    pub tree: String,
    /// The views present: key to the paths the run loaded, sorted and unique.
    pub viewers: BTreeMap<Key, Vec<String>>,
    /// The views closed. A run never reopens, so a late open of one is
    /// ignored.
    pub closed: BTreeSet<Key>,
}

/// The stream root of the viewers of the tree named `tree`: the UUIDv5 of the
/// tree's name, the tree's own root. The domain tells the streams apart.
pub fn tree_viewers_root(tree: &str) -> angzarr_embedded::v1::Uuid {
    angzarr_embedded::v1::Uuid::from_bytes(*sessions::root_of(tree).as_bytes())
}
