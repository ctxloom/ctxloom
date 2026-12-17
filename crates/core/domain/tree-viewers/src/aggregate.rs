//! The tree-viewers aggregate on angzarr-embedded's markup.

use std::collections::BTreeSet;

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Unrefusable};

use crate::domain::{Viewer, ViewerKey};
use crate::state_layer::TreeViewersState;
use crate::{
    Announce, AnnounceEmits, Announced, CloseView, CloseViewEmits, OpenView, OpenViewEmits,
    TreeViewers, ViewClosed, ViewOpened,
};

#[derive(Clone, Debug, Default)]
pub struct TreeViewersAggregate {
    viewers: TreeViewers,
}

impl TreeViewersAggregate {
    /// The folded viewers.
    pub fn state(&self) -> &TreeViewers {
        &self.viewers
    }
}

/// The viewer `viewer` with its paths sorted and unique, so equal loadouts
/// compare equal however they were listed.
fn normalized(mut viewer: Viewer) -> Viewer {
    viewer.paths = viewer
        .paths
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    viewer.bundles = viewer
        .bundles
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    viewer.files.sort_by(|a, b| a.path.cmp(&b.path));
    viewer.files.dedup();
    viewer
}

/// Whether a change of `touched` paths reaches `viewer`: a path it loaded, or,
/// when its loadout names bundles, any path in one of them (a file new to a
/// bundle it draws on is the context's too).
fn views(viewer: &Viewer, touched: &BTreeSet<&str>) -> bool {
    viewer
        .paths
        .iter()
        .any(|path| touched.contains(path.as_str()))
        || (!viewer.bundles.is_empty()
            && touched
                .iter()
                .any(|path| !sessions::touched(&viewer.bundles, &[(*path).to_string()]).is_empty()))
}

fn key_of(viewer: &Viewer) -> (String, String) {
    (viewer.session.clone(), viewer.run.clone())
}

fn key_message(key: &(String, String)) -> ViewerKey {
    ViewerKey {
        session: key.0.clone(),
        run: key.1.clone(),
    }
}

impl TreeViewersAggregate {
    /// A run viewing the tree: recorded when new or when its loadout
    /// changed; nothing when it is present as it is, was closed already, or
    /// comes from an earlier epoch of the run's loadout than the view holds
    /// (a recording that arrived late).
    fn decide_open_view(
        &self,
        cmd: OpenView,
        _ctx: &Context,
    ) -> Result<Option<ViewOpened>, Failed<Unrefusable>> {
        let viewer = normalized(cmd.viewer);
        let key = key_of(&viewer);
        let held = self.viewers.viewers.get(&key);
        // The same view, whatever epoch it was recorded at, is no change.
        let unchanged = held.is_some_and(|held| {
            Viewer {
                epoch: viewer.epoch,
                ..held.clone()
            } == viewer
        });
        let stale = held.is_some_and(|held| held.epoch > viewer.epoch);
        if unchanged || stale || self.viewers.closed.contains(&key) {
            return Ok(None);
        }
        Ok(Some(ViewOpened {
            tree: cmd.tree,
            viewer,
        }))
    }

    /// A run no longer viewing the tree: recorded once, present or not, so
    /// an open that arrives later is ignored.
    fn decide_close_view(
        &self,
        cmd: CloseView,
        _ctx: &Context,
    ) -> Result<Option<ViewClosed>, Failed<Unrefusable>> {
        let key = (cmd.viewer.session.clone(), cmd.viewer.run.clone());
        if self.viewers.closed.contains(&key) {
            return Ok(None);
        }
        Ok(Some(ViewClosed {
            tree: cmd.tree,
            viewer: cmd.viewer,
        }))
    }

    /// A change to the tree: recorded with exactly the viewers that loaded a
    /// touched path; nothing when none did.
    fn decide_announce(
        &self,
        cmd: Announce,
        _ctx: &Context,
    ) -> Result<Option<Announced>, Failed<Unrefusable>> {
        let touched: BTreeSet<&str> = cmd.changes.iter().map(|c| c.path.as_str()).collect();
        let viewers: Vec<Viewer> = self
            .viewers
            .viewers
            .values()
            .filter(|viewer| views(viewer, &touched))
            .cloned()
            .collect();
        if viewers.is_empty() {
            return Ok(None);
        }
        Ok(Some(Announced {
            tree: cmd.tree,
            seq: cmd.seq,
            changes: cmd.changes,
            viewers,
        }))
    }
}

/// The tree-viewers' generated interface: the proto declares each command's
/// emits, and the adapter registered by `register_tree_viewers` carries the
/// rest.
impl crate::domain::TreeViewers for TreeViewersAggregate {
    fn open_view(
        &self,
        cmd: &OpenView,
        ctx: &Context,
    ) -> Result<OpenViewEmits<Self>, Failed<Unrefusable>> {
        self.decide_open_view(cmd.clone(), ctx)
            .map(|event| event.map_or_else(OpenViewEmits::none, Into::into))
    }

    fn close_view(
        &self,
        cmd: &CloseView,
        ctx: &Context,
    ) -> Result<CloseViewEmits<Self>, Failed<Unrefusable>> {
        self.decide_close_view(cmd.clone(), ctx)
            .map(|event| event.map_or_else(CloseViewEmits::none, Into::into))
    }

    fn announce(
        &self,
        cmd: &Announce,
        ctx: &Context,
    ) -> Result<AnnounceEmits<Self>, Failed<Unrefusable>> {
        self.decide_announce(cmd.clone(), ctx)
            .map(|event| event.map_or_else(AnnounceEmits::none, Into::into))
    }

    fn apply_view_opened(state: &mut Self, event: &ViewOpened, _page: &PageContext<'_>) {
        state.viewers.tree.clone_from(&event.tree);
        state
            .viewers
            .viewers
            .insert(key_of(&event.viewer), event.viewer.clone());
    }

    fn apply_view_closed(state: &mut Self, event: &ViewClosed, _page: &PageContext<'_>) {
        let key = (event.viewer.session.clone(), event.viewer.run.clone());
        state.viewers.tree.clone_from(&event.tree);
        state.viewers.viewers.remove(&key);
        state.viewers.closed.insert(key);
    }

    /// An announcement changes no state: the viewers are what they were.
    fn apply_announced(_state: &mut Self, _event: &Announced, _page: &PageContext<'_>) {}

    /// Snapshots the folded viewers as the anchor, which holds every field of
    /// them, in key order.
    fn snapshot(&self) -> Option<TreeViewersState> {
        Some(TreeViewersState {
            tree: self.viewers.tree.clone(),
            viewers: self.viewers.viewers.values().cloned().collect(),
            closed: self.viewers.closed.iter().map(key_message).collect(),
        })
    }

    fn restore(&mut self, anchor: TreeViewersState) -> Result<(), Report> {
        self.viewers = TreeViewers {
            tree: anchor.tree,
            viewers: anchor
                .viewers
                .into_iter()
                .map(|viewer| ((viewer.session.clone(), viewer.run.clone()), viewer))
                .collect(),
            closed: anchor
                .closed
                .into_iter()
                .map(|key| (key.session, key.run))
                .collect(),
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
