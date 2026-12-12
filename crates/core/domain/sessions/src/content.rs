//! What a library change owes a session, judged by content id (rule 5): the
//! fact carries the run's loadout as evidence, and the files the change
//! names are compared with the ids that loadout holds. Pure: the same fact
//! always gives the same answer, and nothing here reads a file, a clock or
//! another aggregate.

use std::collections::BTreeMap;

use crate::context::touched;
use crate::{ContentOwed, LoadedFile, RecordContentChanged};

/// What `fact` owes a session: the files a bundle of the evidence's loadout
/// (or its config) draws on, in the tree the change is of, whose id is not
/// the id the loadout holds for them; none when the evidence holds no
/// loadout, the loadout does not draw on the tree, or every file is as given.
/// A file the loadout never held and the tree no longer holds (an empty id) is
/// no change to the context.
pub(crate) fn owed_by_content(fact: &RecordContentChanged) -> Option<ContentOwed> {
    let loaded = fact.loaded.as_ref()?;
    if !loaded.trees.iter().any(|tree| tree == &fact.tree) {
        return None;
    }
    let held: BTreeMap<(&str, &str), &str> = loaded
        .files
        .iter()
        .map(|file| {
            (
                (file.tree.as_str(), file.path.as_str()),
                file.content_id.as_str(),
            )
        })
        .collect();
    let mut owed: Vec<LoadedFile> = fact
        .changed
        .iter()
        .filter(|file| {
            let given = held
                .get(&(fact.tree.as_str(), file.path.as_str()))
                .copied()
                .unwrap_or_default();
            given != file.content_id
                && !touched(&loaded.bundles, std::slice::from_ref(&file.path)).is_empty()
        })
        .map(|file| LoadedFile {
            tree: fact.tree.clone(),
            path: file.path.clone(),
            content_id: file.content_id.clone(),
        })
        .collect();
    if owed.is_empty() {
        return None;
    }
    owed.sort_by(|a, b| a.path.cmp(&b.path));
    owed.dedup();
    let paths: Vec<String> = owed.iter().map(|file| file.path.clone()).collect();
    Some(ContentOwed {
        tree: fact.tree.clone(),
        bundles: touched(&loaded.bundles, &paths),
        changed: owed,
    })
}

#[cfg(test)]
#[path = "content.test.rs"]
mod tests;
