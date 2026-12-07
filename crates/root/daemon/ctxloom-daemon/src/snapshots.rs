//! The store's snapshots, held to the build that folded them. A snapshot is
//! a cache of a fold, and angzarr reuses one whenever its rules version is
//! compatible, which ctxloom's crates never move: a build whose fold changed
//! would resume from its predecessor's state. So a build that has not purged
//! them yet does, once, at its start, before any command or catch-up reads
//! the store.

use std::fmt;

use angzarr_embedded::angzarr_ports::StoreError;
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use ctxloom_compose::daemon::files::DaemonFiles;

/// Why the snapshots of an earlier build could not be dropped: the start
/// refuses, rather than serve over a fold it cannot vouch for.
#[derive(Debug)]
pub(crate) enum PurgeFailed {
    /// The store did not remove them.
    Store(StoreError),
    /// They were removed, and the build that did was not recorded.
    Unrecorded(std::io::Error),
}

impl fmt::Display for PurgeFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PurgeFailed::Store(error) => write!(f, "{}: {error}", errmsg::UNPURGED),
            PurgeFailed::Unrecorded(error) => write!(f, "{}: {error}", errmsg::UNRECORDED),
        }
    }
}

mod errmsg {
    pub(super) const UNPURGED: &str = "the store's snapshots could not be purged";
    pub(super) const UNRECORDED: &str = "the build that purged the snapshots could not be recorded";
}

/// Purge every snapshot of `store` unless the build `stamp` did already: the
/// number removed, or none when this build had. The build is recorded after
/// the purge, so a start that dies between them purges again, which loses
/// nothing a replay does not give back.
pub(crate) async fn snapshots_for_this_build(
    store: &SqliteStore,
    files: &DaemonFiles,
    stamp: &str,
) -> Result<Option<u64>, PurgeFailed> {
    if files.snapshot_build().as_deref() == Some(stamp) {
        return Ok(None);
    }
    let removed = store.purge_snapshots().await.map_err(PurgeFailed::Store)?;
    files
        .record_snapshot_build(stamp)
        .map_err(PurgeFailed::Unrecorded)?;
    Ok(Some(removed))
}

#[cfg(test)]
#[path = "snapshots.test.rs"]
mod tests;
