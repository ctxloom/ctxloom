//! What the daemon is told of a library's changes, over its door: the library as it is looked at, and each change that a command made.
//! The command does the file work beside the files; the daemon records. A call that cannot be made leaves the change as it is, with its
//! intent, and the next use tells it again: told twice, it is one record (the daemon holds the names it has recorded).

use std::path::Path;

use file_system::{Fs, Kind};

use super::shape::{content_id, Touch};

/// What the daemon is told.
pub trait Told {
    /// The library of `library` (its `.ctxloom`) as it is now, each file with its content id: what differs from the record is recorded
    /// as somebody else's change. `Err` is why the daemon could not be told.
    fn looked(&self, library: &str, files: &[(String, String)]) -> Result<(), String>;

    /// A change that a command made, with the ids it measured: one record under `change`, however often it is told.
    fn made(&self, library: &str, change: &str, files: &[Touch]) -> Result<(), String>;
}

/// Nobody is told: a test that is not about it.
#[cfg(test)]
pub struct Nobody;

#[cfg(test)]
impl Told for Nobody {
    fn looked(&self, _: &str, _: &[(String, String)]) -> Result<(), String> {
        Ok(())
    }

    fn made(&self, _: &str, _: &str, _: &[Touch]) -> Result<(), String> {
        Ok(())
    }
}

/// The files of the library of `tree` that a record follows: the bundles, `config.yaml`, `remotes.yaml` and `lock.yaml`, each with
/// its content id, by path. A link is not followed, and a file that cannot be read is left out.
pub fn listing(fs: &dyn Fs, tree: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for rel in ["config.yaml", "remotes.yaml", "lock.yaml"] {
        if let Ok(bytes) = fs.read(&tree.join(rel)) {
            found.push((rel.to_string(), content_id(&bytes)));
        }
    }
    walk(fs, tree, "content", &mut found);
    found.sort();
    found
}

fn walk(fs: &dyn Fs, tree: &Path, rel: &str, found: &mut Vec<(String, String)>) {
    let Ok(entries) = fs.read_dir(&tree.join(rel)) else {
        return;
    };
    for entry in entries {
        let path = format!("{rel}/{}", entry.name.to_string_lossy());
        match entry.kind {
            Kind::Dir => walk(fs, tree, &path, found),
            Kind::File => {
                if let Ok(bytes) = fs.read(&tree.join(&path)) {
                    found.push((path, content_id(&bytes)));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "tell.test.rs"]
mod tests;
