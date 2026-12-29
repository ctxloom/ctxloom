//! DefaultLibraryChanges: which files the library held when it was first seen, and what changed since. A change that a command made is
//! told by the command, with the ids it measured; a change found by looking is the difference between what is held and what is seen.
//! The state is the aggregate's own: no projection is read.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::*;
use crate::{BY_CTXLOOM, BY_OTHER};

#[derive(Clone, Debug, Default)]
pub struct DefaultLibraryChanges {
    /// Whether the library was seen once: before that nothing is known to differ.
    baselined: bool,
    /// Each file that is there, with its content id, as the record has it.
    files: BTreeMap<String, String>,
    /// The changes told, by name.
    told: BTreeSet<String>,
}

/// The id that names a change that was found: what differed, in the order of the files.
fn found_name(changes: &[Changed]) -> String {
    let mut text = String::from("found");
    for change in changes {
        text.push_str(&format!(
            ":{}:{}:{}",
            change.file, change.before, change.after
        ));
    }
    text
}

impl DefaultLibraryChanges {
    /// What differs between the files held and `seen`, in the order of the paths: a file that is not seen any more is gone.
    fn differences(&self, seen: &[File]) -> Vec<Changed> {
        let seen: BTreeMap<&str, &str> = seen
            .iter()
            .map(|file| (file.path.as_str(), file.id.as_str()))
            .collect();
        let held = self
            .files
            .iter()
            .map(|(path, id)| (path.as_str(), id.as_str()));
        let mut paths: BTreeSet<&str> = held.clone().map(|(path, _)| path).collect();
        paths.extend(seen.keys().copied());
        let held: BTreeMap<&str, &str> = held.collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let before = held.get(path).copied().unwrap_or_default();
                let after = seen.get(path).copied().unwrap_or_default();
                (before != after).then(|| Changed {
                    file: path.to_string(),
                    before: before.to_string(),
                    after: after.to_string(),
                })
            })
            .collect()
    }
}

impl DefaultLibraryChanges {
    /// The first sight of the library, told once.
    fn baseline(&self, files: &[File]) -> Option<LibraryBaselined> {
        (!self.baselined).then(|| LibraryBaselined {
            files: files.to_vec(),
        })
    }

    /// A change that a command made: one record however often it is told.
    fn record(&self, change: &str, files: &[Changed]) -> Option<ChangeRecorded> {
        (!self.told.contains(change) && !files.is_empty()).then(|| ChangeRecorded {
            change: change.to_string(),
            by: BY_CTXLOOM.to_string(),
            files: files.to_vec(),
        })
    }

    /// What was seen that differs from what is held: somebody else's change. Before the first sight nothing is known to differ.
    fn observe(&self, seen: &[File]) -> Option<ChangeRecorded> {
        if !self.baselined {
            return None;
        }
        let found = self.differences(seen);
        (!found.is_empty()).then(|| ChangeRecorded {
            change: found_name(&found),
            by: BY_OTHER.to_string(),
            files: found,
        })
    }

    fn fold_baselined(&mut self, event: &LibraryBaselined) {
        self.baselined = true;
        self.files = event
            .files
            .iter()
            .map(|file| (file.path.clone(), file.id.clone()))
            .collect();
    }

    fn fold_recorded(&mut self, event: &ChangeRecorded) {
        self.told.insert(event.change.clone());
        for changed in &event.files {
            match changed.after.is_empty() {
                true => self.files.remove(&changed.file),
                false => self
                    .files
                    .insert(changed.file.clone(), changed.after.clone()),
            };
        }
    }
}

impl LibraryChanges for DefaultLibraryChanges {
    fn baseline_library(
        &self,
        fact: &BaselineLibrary,
        _ctx: &Context,
    ) -> Result<BaselineLibraryEmits, Bug> {
        Ok(self
            .baseline(&fact.files)
            .map_or_else(BaselineLibraryEmits::none, Into::into))
    }

    fn record_change(&self, fact: &RecordChange, _ctx: &Context) -> Result<RecordChangeEmits, Bug> {
        Ok(self
            .record(&fact.change, &fact.files)
            .map_or_else(RecordChangeEmits::none, Into::into))
    }

    fn observe_library(
        &self,
        fact: &ObserveLibrary,
        _ctx: &Context,
    ) -> Result<ObserveLibraryEmits, Bug> {
        Ok(self
            .observe(&fact.files)
            .map_or_else(ObserveLibraryEmits::none, Into::into))
    }

    fn apply_library_baselined(
        state: &mut Self,
        event: &LibraryBaselined,
        _page: &PageContext<'_>,
    ) {
        state.fold_baselined(event);
    }

    fn apply_change_recorded(state: &mut Self, event: &ChangeRecorded, _page: &PageContext<'_>) {
        state.fold_recorded(event);
    }
}

#[cfg(test)]
#[path = "default_library_changes.test.rs"]
mod tests;
