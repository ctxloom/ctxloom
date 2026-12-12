//! What a change of a tree announces: the tree's name and the paths it
//! touched with their content ids, read off the event that recorded it.
//!
//! A viewer of the tree is told by a policy that folds these events
//! (`tree-viewers`' `Announce`); the paths and ids are the events' own, so a
//! policy reads nothing back from the tree. A content id is the SHA-256 of
//! the file's bytes ([`crate::content_id`]); a path that is gone has none.

use crate::LibraryEvent;

/// The paths a change touched, with their content ids (empty: gone).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Announcement {
    /// The tree's name.
    pub tree: String,
    /// Each touched path and its content id, in the event's order.
    pub paths: Vec<(String, String)>,
}

/// What `event` announces, or none for an event that changes no path of the
/// tree: an observation's changes (a rename's old path gone), and a step
/// done's observed files.
pub fn announced(event: &LibraryEvent) -> Option<Announcement> {
    match event {
        LibraryEvent::TreeObserved(observed) => Some(Announcement {
            tree: observed.name.clone(),
            paths: observed
                .changes
                .iter()
                .flat_map(|change| {
                    let own = (change.path.clone(), change.to_oid.clone());
                    let moved = (!change.from_path.is_empty())
                        .then(|| (change.from_path.clone(), String::new()));
                    std::iter::once(own).chain(moved)
                })
                .collect(),
        }),
        LibraryEvent::StepApplied(applied) => Some(Announcement {
            tree: applied.name.clone(),
            paths: applied
                .observed
                .iter()
                .map(|file| (file.path.clone(), file.oid.clone()))
                .collect(),
        }),
        _ => None,
    }
}
