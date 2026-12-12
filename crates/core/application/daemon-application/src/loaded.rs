//! What a run's context is assembled from: the files of the library trees a
//! checkouts projection holds that a loadout draws on, each with its content
//! id, the loadout the run records.

/// The library trees a checkouts projection held at an instant, each file of
/// them with the content id the record held then: read BEFORE a run's context
/// is assembled, so a change recorded while it is assembled is past what the
/// loadout holds and is owed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    trees: Vec<String>,
    files: Vec<runs::LoadedFile>,
}

impl Snapshot {
    /// What `checkouts` holds of the trees `wanted` names: every file with an
    /// id (a path the record holds gone is left out).
    pub fn of(
        checkouts: &library_checkout::LibraryCheckout,
        wanted: impl Fn(&str) -> bool,
    ) -> Snapshot {
        let mut trees: Vec<String> = Vec::new();
        let mut files: Vec<runs::LoadedFile> = Vec::new();
        for tree in checkouts.trees().filter(|tree| wanted(&tree.name)) {
            trees.push(tree.name.clone());
            files.extend(
                tree.resources
                    .iter()
                    .filter(|(_, resource)| !resource.oid.is_empty())
                    .map(|(path, resource)| runs::LoadedFile {
                        tree: tree.name.clone(),
                        path: path.clone(),
                        content_id: resource.oid.clone(),
                    }),
            );
        }
        trees.sort();
        files.sort_by(|a, b| (&a.tree, &a.path).cmp(&(&b.tree, &b.path)));
        Snapshot { trees, files }
    }

    /// `loadout` with the trees it draws on, and the files of them a bundle
    /// of it (or the tree's config) draws on, at the ids this snapshot held.
    pub fn loaded(&self, loadout: runs::Loadout) -> runs::Loadout {
        let files = self
            .files
            .iter()
            .filter(|file| {
                !sessions::touched(&loadout.bundles, std::slice::from_ref(&file.path)).is_empty()
            })
            .cloned()
            .collect();
        runs::Loadout {
            trees: self.trees.clone(),
            files,
            ..loadout
        }
    }
}

#[cfg(test)]
#[path = "loaded.test.rs"]
mod tests;
