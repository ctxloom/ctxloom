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

use angzarr_embedded::markup::Outputs;
use angzarr_embedded::v1::Uuid;
use sessions::{parse_id, LoadedFile, Loadout, RecordContentChanged, SessionRoot};
use tree_viewers::{Announced, Viewer};

use crate::domain::{
    AggregateRoot, Bug, FanOutToViewersPolicy, FanOutToViewersPolicySends, PolicyContext,
};

/// `Announced` on a tree's viewers → `RecordContentChanged` on each viewer's
/// session.
#[derive(Clone, Debug, Default)]
pub struct FanOutToViewers;

impl FanOutToViewersPolicy for FanOutToViewers {
    fn announced(
        &self,
        announced: &Announced,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<FanOutToViewersPolicySends>, Bug> {
        let mut outputs = Outputs::new();
        for viewer in &announced.viewers {
            // A viewer whose session is no stream id has no one to tell.
            let Ok(session) = parse_id(&viewer.session) else {
                continue;
            };
            outputs = outputs.send_to(
                SessionRoot::of(Uuid::from_bytes(*session.as_bytes())),
                told(announced, viewer),
            );
        }
        Ok(outputs)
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

#[cfg(test)]
#[path = "viewers_fanout.test.rs"]
mod tests;
