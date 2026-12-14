//! Which generation of the store a file is: the one this build opens, or the previous one, which
//! this build cannot (its wire was reshaped under the same wire version, and angzarr migrates no
//! store across a migration rewritten in place). A file is judged by what angzarr's own
//! read-only probes say of it (`ledger_at`, `detect_wire_at`: nothing migrated, nothing
//! written), so a store is told old BEFORE an open could back it up or refuse it.
//!
//! The probe reads a file as it is, and a read of a WAL file makes the log and shared memory
//! beside it, so a caller judges a COPY of a store, never the store itself.

use std::path::Path;

use angzarr_embedded::angzarr_store_sqlite::connect::{self, Settings};
use angzarr_embedded::angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::StoreError;

/// What a store file is, to this build.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Generation {
    /// There is no file.
    Absent,
    /// This build opens it: its ledger is a prefix of the build's migrations, and every row of
    /// it is in the wire shape this build reads. (A store with migrations still pending is
    /// current: the open applies them.)
    Current,
    /// An earlier generation wrote it: it is exported by the build that did, and carried. `level`
    /// is its ledger's top migration (the level a backup of it is named by).
    Previous { level: u64 },
}

/// The generation of the store file at `path`, a real path on disk (and, for the reason in the
/// module, a copy). Nothing is migrated, backed up or written but what SQLite's own reading
/// makes beside the file.
pub async fn judge(path: &Path) -> Result<Generation, StoreError> {
    judged_with(path, Settings::default()).await
}

/// As [`judge`], the file opened IMMUTABLE and read-only: SQLite makes no log or shared memory
/// beside it, so a store is judged where it lies; the price is that a log beside it is ignored,
/// so only a verdict of `Current` or `Absent` is to be trusted.
pub async fn judge_immutable(path: &Path) -> Result<Generation, StoreError> {
    let options = SqliteConnectOptions::new().immutable(true);
    judged_with(
        path,
        Settings {
            options,
            ..Settings::default()
        },
    )
    .await
}

async fn judged_with(path: &Path, settings: Settings) -> Result<Generation, StoreError> {
    let Some(ledger) = connect::ledger_at(path, &settings).await? else {
        return Ok(Generation::Absent);
    };
    // A ledger of the first migration only is an earlier event store's, which the opener refuses
    // by its own account (naming a backup); it is no store of either generation, and no carry
    // takes it.
    if ledger.iter().map(|applied| applied.version).eq([1]) {
        return Ok(Generation::Current);
    }
    let level = ledger.last().map_or(0, |applied| applied.version);
    let build = SqliteStore::build_migrations();
    let prefix = ledger.len() <= build.len()
        && ledger.iter().zip(&build).all(|(applied, own)| {
            applied.version == own.version && applied.checksum == own.checksum && applied.success
        });
    if !prefix {
        return Ok(Generation::Previous { level });
    }
    let wire = connect::detect_wire_at(path, &settings).await?;
    let old = |counts: &angzarr_embedded::angzarr_store_sqlite::ShapeCounts| {
        counts.v0 > 0 || counts.unrecognised > 0
    };
    Ok(
        match wire.refusal.is_some() || old(&wire.pages) || old(&wire.snapshots) {
            true => Generation::Previous { level },
            false => Generation::Current,
        },
    )
}

#[cfg(test)]
#[path = "generation.test.rs"]
mod tests;
