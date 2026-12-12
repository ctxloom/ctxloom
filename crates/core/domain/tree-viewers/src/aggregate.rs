//! The tree-viewers aggregate on angzarr-embedded's markup.

use std::collections::BTreeSet;

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Snapshots, Unrefusable};
use angzarr_embedded_macros::{aggregate, applies, handles_cmd};

use crate::generated::{TreeViewersState, Viewer, ViewerKey};
use crate::{
    Announce, Announced, CloseView, OpenView, TreeViewers, TreeViewersCommand, TreeViewersEvent,
    ViewClosed, ViewOpened,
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

/// Snapshots the folded viewers as the anchor, which holds every field of
/// them, in key order.
impl Snapshots for TreeViewersAggregate {
    type Anchor = TreeViewersState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        Some(TreeViewersState {
            tree: self.viewers.tree.clone(),
            viewers: self.viewers.viewers.values().cloned().collect(),
            closed: self.viewers.closed.iter().map(key_message).collect(),
        })
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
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

#[aggregate(domain = "tree-viewers", command = TreeViewersCommand, event = TreeViewersEvent)]
impl TreeViewersAggregate {
    /// A run viewing the tree: recorded when new or when its loadout
    /// changed; nothing when it is present as it is, was closed already, or
    /// comes from an earlier epoch of the run's loadout than the view holds
    /// (a recording that arrived late).
    #[handles_cmd(OpenView)]
    fn open(
        &self,
        cmd: OpenView,
        ctx: &Context,
    ) -> Result<Option<ViewOpened>, Failed<Unrefusable>> {
        let _ = ctx;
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
    #[handles_cmd(CloseView)]
    fn close(
        &self,
        cmd: CloseView,
        ctx: &Context,
    ) -> Result<Option<ViewClosed>, Failed<Unrefusable>> {
        let _ = ctx;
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
    #[handles_cmd(Announce)]
    fn announce(
        &self,
        cmd: Announce,
        ctx: &Context,
    ) -> Result<Option<Announced>, Failed<Unrefusable>> {
        let _ = ctx;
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

    #[applies(ViewOpened)]
    fn opened(&mut self, event: ViewOpened, page: &PageContext) {
        let _ = page;
        self.viewers.tree = event.tree;
        self.viewers
            .viewers
            .insert(key_of(&event.viewer), event.viewer);
    }

    #[applies(ViewClosed)]
    fn closed(&mut self, event: ViewClosed, page: &PageContext) {
        let _ = page;
        let key = (event.viewer.session, event.viewer.run);
        self.viewers.tree = event.tree;
        self.viewers.viewers.remove(&key);
        self.viewers.closed.insert(key);
    }

    /// An announcement changes no state: the viewers are what they were.
    #[applies(Announced)]
    fn announced(&mut self, event: Announced, page: &PageContext) {
        let _ = (event, page);
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
