//! The daemon's composition of per-project seal keys (owner ruling
//! 2026-11-27): what the application needs of a project ([`Registered`]: its
//! id), a cache of each project's key set keyed by its id and its key file's
//! stat ([`Cached`]: edge state like the scanner's memo, never projector
//! state).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use file_system::Fs;
use run_ports::{KeySet, ProjectEvidence, ProjectFacts, ProjectSecrets, SealingError};
use session_index::SessionIndexes;

/// What the daemon's projections say of a project, by its id (its harp).
pub(crate) struct Registered {
    pub(crate) index: SessionIndexes,
}

/// The registered row of `project` (its harp is its id).
pub(crate) fn row_of(index: &SessionIndexes, project: &str) -> Option<session_index::ProjectRow> {
    index.index().project_identified_by(project)
}

impl ProjectFacts for Registered {
    fn evidence(&self, project: &str) -> Option<ProjectEvidence> {
        let row = row_of(&self.index, project)?;
        Some(ProjectEvidence {
            project_id: row.project_id,
        })
    }
}

/// The SHA-256 of a project's key file when its key set was read (none: no
/// file yet). It is a digest of the key and never shown: its `Debug` is blank.
#[derive(Clone, PartialEq, Eq)]
struct Stamp(Option<[u8; 32]>);

impl std::fmt::Debug for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stamp")
    }
}

/// Each project's key set, by its id, read again when the digest of its key
/// file's bytes moves, so a key replaced by hand while the daemon runs is read
/// anew, same length or not. The id is the identity the key's path has too;
/// the caller refuses a project with none.
pub(crate) struct Cached {
    pub(crate) fs: Arc<dyn Fs>,
    pub(crate) inner: Arc<dyn ProjectSecrets>,
    /// ctxloom's home: the key files are under it.
    home: PathBuf,
    sets: Mutex<BTreeMap<String, (Stamp, KeySet)>>,
}

impl Cached {
    pub(crate) fn new(fs: Arc<dyn Fs>, inner: Arc<dyn ProjectSecrets>, home: &Path) -> Cached {
        Cached {
            fs,
            inner,
            home: home.to_path_buf(),
            sets: Mutex::new(BTreeMap::new()),
        }
    }
}

impl ProjectSecrets for Cached {
    fn key_set(&self, project: &str, evidence: &ProjectEvidence) -> Result<KeySet, SealingError> {
        let stamp = Stamp(ctxloom_sealing::stored_key_digest(
            &*self.fs,
            &self.home,
            &evidence.project_id,
        ));
        let mut sets = self.sets.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((held, keys)) = sets.get(&evidence.project_id) {
            if *held == stamp {
                return Ok(keys.clone());
            }
        }
        let keys = self.inner.key_set(project, evidence);
        match &keys {
            Ok(keys) => {
                // The stamp was taken before the read, so a key made by this
                // very read leaves a stale stamp: the next call reads again,
                // once, and then stands.
                sets.insert(evidence.project_id.clone(), (stamp, keys.clone()));
            }
            Err(_) => {
                sets.remove(&evidence.project_id);
            }
        }
        keys
    }
}

#[cfg(test)]
#[path = "project_secrets.test.rs"]
mod tests;
