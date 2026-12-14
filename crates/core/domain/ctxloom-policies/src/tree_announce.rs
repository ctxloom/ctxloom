//! The tree-announce policy: a change recorded on a library tree is announced
//! to the tree's viewers.
//!
//! The event names the tree and the paths it changed with their content ids
//! (`library_tree::announced`), so the policy reads nothing back. Its command
//! carries the library event's own sequence as the announcement's `seq`, and
//! the kernel keys it from this policy's `NAME` and that event, so a replay
//! announces nothing twice.

use angzarr_embedded::markup::Outputs;
use library_tree::{announced, LibraryEvent, StepApplied, TreeObserved};
use tree_viewers::{tree_viewers_root, Announce, Change, TreeViewersRoot};

use crate::domain::{
    AggregateRoot, AnnounceTreeChangePolicy, AnnounceTreeChangePolicySends, Bug, PolicyContext,
};

/// A change on a library tree → `Announce` on that tree's viewers.
#[derive(Clone, Debug, Default)]
pub struct AnnounceTreeChange;

impl AnnounceTreeChange {
    /// The announcement `event` owes, at the sequence of the page it was recorded on.
    fn announce(
        event: &LibraryEvent,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTreeChangePolicySends>, Bug> {
        let seq = ctx.trigger().sequence.as_ref().map_or(0, |at| at.sequence);
        Ok(match announce_of(event, seq) {
            Some(announce) => Outputs::new().send_to(
                TreeViewersRoot::of(tree_viewers_root(&announce.tree)),
                announce,
            ),
            None => Outputs::new(),
        })
    }
}

impl AnnounceTreeChangePolicy for AnnounceTreeChange {
    fn tree_observed(
        &self,
        event: &TreeObserved,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTreeChangePolicySends>, Bug> {
        Self::announce(&LibraryEvent::TreeObserved(event.clone()), ctx)
    }

    fn step_applied(
        &self,
        event: &StepApplied,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTreeChangePolicySends>, Bug> {
        Self::announce(&LibraryEvent::StepApplied(event.clone()), ctx)
    }
}

/// The announcement of `event`, recorded at `seq` of its tree's stream; none
/// for an event that changes no path.
fn announce_of(event: &LibraryEvent, seq: u64) -> Option<Announce> {
    let announcement = announced(event).filter(|a| !a.paths.is_empty())?;
    Some(Announce {
        tree: announcement.tree,
        seq,
        changes: announcement
            .paths
            .into_iter()
            .map(|(path, content_id)| Change { path, content_id })
            .collect(),
    })
}

#[cfg(test)]
#[path = "tree_announce.test.rs"]
mod tests;
