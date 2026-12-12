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

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{RunAggregate, RunEvent};
use tree_viewers::{
    tree_viewers_root, Change, CloseView, OpenView, TreeViewersAggregate, Viewer, ViewerKey,
};

/// `LoadoutRecorded` on a run → `OpenView` on each tree it drew on.
pub(crate) struct OpenViews;

impl Policy for OpenViews {
    const NAME: &'static str = "ctxloom-policies::open_views";
    type Source = RunAggregate;
    type Target = TreeViewersAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<TreeViewersAggregate>>, Report> {
        let RunEvent::LoadoutRecorded(recorded) =
            RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let run = ctx.source_root().to_string();
        let mut commands = Commands::none();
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
            commands = commands.to(
                tree_viewers_root(tree),
                OpenView {
                    tree: tree.clone(),
                    viewer,
                },
            );
        }
        Ok(Some(commands))
    }
}

/// `RunEnded` on a run → `CloseView` on each tree it viewed.
pub(crate) struct CloseViews;

impl Policy for CloseViews {
    const NAME: &'static str = "ctxloom-policies::close_views";
    type Source = RunAggregate;
    type Target = TreeViewersAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<TreeViewersAggregate>>, Report> {
        let RunEvent::RunEnded(ended) = RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let run = ctx.source_root().to_string();
        let mut commands = Commands::none();
        for tree in &ended.viewed_trees {
            commands = commands.to(
                tree_viewers_root(tree),
                CloseView {
                    tree: tree.clone(),
                    viewer: ViewerKey {
                        session: ended.session.clone(),
                        run: run.clone(),
                    },
                },
            );
        }
        Ok((!ended.viewed_trees.is_empty()).then_some(commands))
    }
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(OpenViews)
        .expect("the open-views policy registers once");
    registry
        .policy(CloseViews)
        .expect("the close-views policy registers once");
}

#[cfg(test)]
#[path = "view_open_close.test.rs"]
mod tests;
