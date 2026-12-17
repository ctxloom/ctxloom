//! `GetTreeState`: what the daemon's record holds of one library tree, by
//! path (ids only, never bytes), so a station can reconcile its files with
//! the record before it plans a write. Read from the `library-checkout`
//! projection the observations keep.

use daemon_proto::v1;
use library_tree::Library;
use run_ports::Edge;

use crate::{Api, ApiError};

/// `tree`'s state: its files at their content ids in path order; empty when the record holds
/// no such tree. The wire's `head` stays empty: the record holds no commit (the wire field goes
/// with the proto split).
pub(crate) fn tree_state_of(tree: &str, library: Option<&Library>) -> v1::TreeState {
    let entries = library
        .map(|library| {
            library
                .listed()
                .into_iter()
                .map(|(path, content_id)| v1::TreeEntry { path, content_id })
                .collect()
        })
        .unwrap_or_default();
    v1::TreeState {
        tree: tree.to_string(),
        head: String::new(),
        entries,
    }
}

impl<E: Edge + 'static> Api<E> {
    /// `GetTreeState`: the record's state of the tree named.
    pub async fn get_tree_state(
        &self,
        request: v1::GetTreeStateRequest,
    ) -> Result<v1::TreeState, ApiError> {
        // A daemon that observes no library serves no tree state: not that
        // something broke.
        let (observations, _) = self
            .observing
            .as_ref()
            .ok_or_else(|| ApiError::Unimplemented {
                method: "GetTreeState".to_string(),
            })?;
        if request.tree.is_empty() {
            return Err(ApiError::stream_id_invalid(sessions::IdInvalid {
                id: request.tree,
            }));
        }
        let root = library_tree::tree_root(&request.tree);
        let checkouts = observations.checkouts();
        let held = checkouts.checkouts();
        Ok(tree_state_of(&request.tree, held.tree(&root)))
    }
}

#[cfg(test)]
#[path = "tree_state.test.rs"]
mod tests;
