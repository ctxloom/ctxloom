//! The viewers fan-out policy: an announcement of a tree change, with exactly
//! the viewers it touches, becomes one `RecordContentChanged` per viewer's
//! session.
//!
//! A policy reads no stream but the event it answers, so the viewer carries
//! the evidence (what its run's context holds of the tree: each loaded path's
//! content id, and the loadout's bundles); this policy puts it in the fact,
//! and the session decides what the change owes it (rule 5). The fact is a
//! keyed fact of the session's stream, recorded through the coordinator, so a
//! replay of the announcement owes nothing twice.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use sessions::{parse_id, LoadedFile, Loadout, RecordContentChanged, SessionAggregate};
use tree_viewers::{Announced, TreeViewersAggregate, TreeViewersEvent, Viewer};

/// `Announced` on a tree's viewers → `RecordContentChanged` on each viewer's
/// session.
pub(crate) struct FanOutToViewers;

impl Policy for FanOutToViewers {
    const NAME: &'static str = "ctxloom-policies::fan_out_to_viewers";
    type Source = TreeViewersAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let TreeViewersEvent::Announced(announced) =
            TreeViewersEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let mut commands = Commands::none();
        let mut any = false;
        for viewer in &announced.viewers {
            // A viewer whose session is no stream id has no one to tell.
            let Ok(session) = parse_id(&viewer.session) else {
                continue;
            };
            any = true;
            commands = commands.fact(
                Uuid::from_bytes(*session.as_bytes()),
                told(&announced, viewer),
            );
        }
        Ok(any.then_some(commands))
    }
}

/// The change `announced` as `viewer`'s session is told it: the changed
/// files with the ids they hold now, and the viewer's run's loadout of the
/// tree as the evidence to judge them by.
fn told(announced: &Announced, viewer: &Viewer) -> RecordContentChanged {
    let file = |path: &str, content_id: &str| LoadedFile {
        tree: announced.tree.clone(),
        path: path.to_string(),
        content_id: content_id.to_string(),
    };
    RecordContentChanged {
        tree: announced.tree.clone(),
        changed: announced
            .changes
            .iter()
            .map(|change| file(&change.path, &change.content_id))
            .collect(),
        loaded: Some(Loadout {
            trees: vec![announced.tree.clone()],
            bundles: viewer.bundles.clone(),
            files: viewer
                .files
                .iter()
                .map(|loaded| file(&loaded.path, &loaded.content_id))
                .collect(),
            agent: String::new(),
            profiles: Vec::new(),
        }),
    }
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(FanOutToViewers)
        .expect("the viewers fan-out policy registers once");
}

#[cfg(test)]
#[path = "viewers_fanout.test.rs"]
mod tests;
