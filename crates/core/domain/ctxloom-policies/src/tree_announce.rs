//! The tree-announce policy: a change recorded on a library tree is announced
//! to the tree's viewers.
//!
//! The event names the tree and the paths it changed with their content ids
//! (`library_tree::announced`), so the policy reads nothing back. Its command
//! carries the library event's own sequence as the announcement's `seq`, and
//! the kernel keys it from this policy's `NAME` and that event, so a replay
//! announces nothing twice.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::{Any, Payload as _, Registry};
use library_tree::{announced, LibraryAggregate, LibraryEvent};
use tree_viewers::{tree_viewers_root, Announce, Change, TreeViewersAggregate};

/// A change on a library tree → `Announce` on that tree's viewers.
pub(crate) struct AnnounceTreeChange;

impl Policy for AnnounceTreeChange {
    const NAME: &'static str = "ctxloom-policies::announce_tree_change";
    type Source = LibraryAggregate;
    type Target = TreeViewersAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<TreeViewersAggregate>>, Report> {
        let event = LibraryEvent::from_any(event).map_err(|e| Report::of(&e))?;
        let seq = ctx.trigger().sequence;
        Ok(announce_of(&event, seq)
            .map(|announce| Commands::none().to(tree_viewers_root(&announce.tree), announce)))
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

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(AnnounceTreeChange)
        .expect("the tree-announce policy registers once");
}

#[cfg(test)]
#[path = "tree_announce.test.rs"]
mod tests;
