//! The view policies: a run's loadout opens its view on each library tree it
//! drew on, and its end closes them (the `tree-viewers` domain keys a view by
//! `(session, run)` and is idempotent, so an at-least-once or out-of-order
//! delivery of either is safe).
//!
//! A policy reads no stream but the event it answers, so the events carry
//! what each needs: `LoadoutRecorded` the loadout and the run's session, and
//! `RunEnded` every tree the run viewed. Opening a tree takes the files and
//! ids the loadout holds OF THAT TREE, which the viewer carries as the
//! evidence the announcement's fan-out hands the session.

use angzarr_embedded::markup::Outputs;
use library_tree::TreeName;
use runs::{LoadoutRecorded, RunEnded};
use tree_viewers::{
    tree_viewers_root, Change, CloseView, OpenView, TreeViewersRoot, Viewer, ViewerKey,
};

use crate::trust_announce::CONFIG_PATH;

use crate::domain::{
    AggregateRoot, Bug, CloseViewsPolicy, CloseViewsPolicySends, OpenViewsPolicy,
    OpenViewsPolicySends, PolicyContext,
};

/// `LoadoutRecorded` on a run → `OpenView` on each tree it drew on.
#[derive(Clone, Debug, Default)]
pub struct OpenViews;

impl OpenViewsPolicy for OpenViews {
    fn loadout_recorded(
        &self,
        recorded: &LoadoutRecorded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OpenViewsPolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        let mut outputs = Outputs::new();
        for tree in &recorded.loadout.trees {
            let files: Vec<Change> = recorded
                .loadout
                .files
                .iter()
                .filter(|file| &file.tree == tree)
                .map(|file| Change {
                    path: file.path.clone(),
                    content_id: file.content_id.clone(),
                })
                .collect();
            let viewer = Viewer {
                session: recorded.session.clone(),
                run: run.clone(),
                paths: files.iter().map(|file| file.path.clone()).collect(),
                files,
                bundles: recorded.loadout.bundles.clone(),
                epoch: recorded.epoch,
            };
            outputs = outputs.send_to(
                TreeViewersRoot::of(tree_viewers_root(tree)),
                OpenView {
                    tree: tree.clone(),
                    viewer,
                },
            );
        }
        for trust in trusts_of(&recorded.loadout.trees) {
            let files: Vec<Change> = recorded
                .loadout
                .files
                .iter()
                .filter(|file| file.tree == trust)
                .map(|file| Change {
                    path: file.path.clone(),
                    content_id: file.content_id.clone(),
                })
                .collect();
            let viewer = Viewer {
                session: recorded.session.clone(),
                run: run.clone(),
                paths: vec![CONFIG_PATH.to_string()],
                files,
                bundles: recorded.loadout.bundles.clone(),
                epoch: recorded.epoch,
            };
            outputs = outputs.send_to(
                TreeViewersRoot::of(tree_viewers_root(&trust)),
                OpenView {
                    tree: trust,
                    viewer,
                },
            );
        }
        Ok(outputs)
    }
}

/// The trusts of the projects whose checkout trees are among `trees`, sorted,
/// each once: a run that drew on a project's checkout holds a context built
/// under that project's trust, so it views the trust as it views the tree.
fn trusts_of(trees: &[String]) -> Vec<String> {
    let projects: std::collections::BTreeSet<String> = trees
        .iter()
        .filter_map(|tree| match TreeName::parse_checkout(tree)? {
            TreeName::Checkout { project, .. } => Some(trust::trust_name(&project)),
            TreeName::Home { .. } => None,
        })
        .collect();
    projects.into_iter().collect()
}

/// `RunEnded` on a run → `CloseView` on each tree it viewed.
#[derive(Clone, Debug, Default)]
pub struct CloseViews;

impl CloseViewsPolicy for CloseViews {
    fn run_ended(
        &self,
        ended: &RunEnded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<CloseViewsPolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        let mut outputs = Outputs::new();
        let trusts = trusts_of(&ended.viewed_trees);
        for tree in ended.viewed_trees.iter().chain(&trusts) {
            outputs = outputs.send_to(
                TreeViewersRoot::of(tree_viewers_root(tree)),
                CloseView {
                    tree: tree.clone(),
                    viewer: ViewerKey {
                        session: ended.session.clone(),
                        run: run.clone(),
                    },
                },
            );
        }
        Ok(outputs)
    }
}

#[cfg(test)]
#[path = "view_open_close.test.rs"]
mod tests;
