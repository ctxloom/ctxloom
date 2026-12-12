//! Where a run's loadout reads the files it names: the daemon's record of the
//! library trees.

use run_application::{LoadoutSource, Snapshot};

/// The trees a project's runs draw on (each checkout's, and the home's), read
/// from the checkouts projection the daemon's kernel folds.
pub(crate) struct CheckoutLoadouts {
    pub(crate) checkouts: library_checkout::LibraryCheckouts,
}

impl LoadoutSource for CheckoutLoadouts {
    fn snapshot(&self, project_harp: &str) -> Snapshot {
        let prefix = format!("projects/{project_harp}/checkouts/");
        let seen = daemon_application::loaded::Snapshot::of(&self.checkouts.checkouts(), |tree| {
            tree == library_tree::HOME_TREE || tree.starts_with(&prefix)
        });
        Box::new(move |named| seen.loaded(named))
    }
}

#[cfg(test)]
#[path = "loadouts.test.rs"]
mod tests;
