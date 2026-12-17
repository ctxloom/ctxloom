//! The daemon's composition of per-project seal keys (owner ruling
//! 2026-11-27): what the application needs of a project ([`Registered`]: its
//! id), a cache of each project's key set keyed by its id and its key file's
//! stat ([`Cached`]: edge state like the scanner's memo, never projector
//! state),
//! and the telling of a key set's ids to the project's stream
//! ([`Announcing`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use file_system::Fs;
use run_ports::{
    Edge, KeySet, KeysSeen, ProjectEvidence, ProjectFacts, ProjectSecrets, SealingError,
};
use session_index::SessionIndexes;

/// What the daemon's projections say of a project, by its harp or its id.
pub(crate) struct Registered {
    pub(crate) index: SessionIndexes,
}

/// The registered row of `project`, by harp else by id.
pub(crate) fn row_of(index: &SessionIndexes, project: &str) -> Option<session_index::ProjectRow> {
    let index = index.index();
    index
        .project_identified_by(project)
        .or_else(|| index.project_identified_by(project))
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

/// Tells a key set's ids to its project's stream: `RecordSealKeySeen`, one
/// per key, through the core's own edge, off the calling thread (the sealing
/// port is synchronous). A resend is a DUPLICATE and a lost one is told
/// again by the next set.
pub(crate) struct Announcing<E> {
    pub(crate) edge: Arc<E>,
    pub(crate) index: SessionIndexes,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl<E: Edge + 'static> KeysSeen for Announcing<E> {
    fn seen(&self, project: &str, keys: &KeySet) {
        let Some(row) = row_of(&self.index, project) else {
            return;
        };
        let cover = angzarr_embedded::v1::Cover {
            aggregate: projects::PROJECTS_DOMAIN.to_string(),
            root: Some(sessions::project_id_root(&row.project_id)),
            edition: None,
        };
        let told = std::iter::once((keys.current(), true))
            .chain(keys.earlier().iter().map(|key| (key, false)))
            .map(|(key, current)| {
                let fact = projects::RecordSealKeySeen {
                    key_id: key.id.clone(),
                    fingerprint: key.fingerprint.clone(),
                    current,
                };
                let id = format!("sealkey:{}:{}:{current}", row.project_id, key.id);
                sessions::fact_book(cover.clone(), &fact, &id)
            })
            .collect::<Vec<_>>();
        let edge = Arc::clone(&self.edge);
        self.runtime.spawn(async move {
            for book in told {
                let _ = edge.record(book).await;
            }
        });
    }
}

#[cfg(test)]
#[path = "project_secrets.test.rs"]
mod tests;
