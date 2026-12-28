//! A run's kept record, read by the daemon: of a run whose runner is gone, and of one whose runner lives and writes. The record is the SQLite
//! file that the runner wrote its run's stream to, alone in it. It is read through angzarr's own store, on connections made for the call
//! and ended with it, and what that does to the file depends on the runner:
//!
//! - **Gone:** angzarr's open (`connect::to_read`) brings a record in an older form forward first, backed up, behind `BEGIN IMMEDIATE`: the
//!   migrators take turns, and each after the first finds nothing to do, so a runner that opens the record at that moment (the next one of
//!   the worker) and this read do not undo each other. Otherwise nothing is written.
//! - **Lives:** the record is never brought forward, whatever its form: a runner has it open as its one writer, and a store changed under a
//!   program that has it open is refused by that program at its next opening. A record already in this build's form is read as it
//!   stands (it is in WAL, so the read waits on no writer and holds none up: the pages of the transactions that ended, whole, and nothing of
//!   one that is open). An older one is not opened at all, only its ledger is looked at, and the answer is [`Record::Behind`].

use std::path::PathBuf;

use angzarr_embedded::angzarr_proto::v1::EventPage;
use angzarr_embedded_host::{file_system, os};
use angzarr_ports::{ReadStore as _, ReadUnit as _, StreamRef};
use angzarr_store_sqlite::connect::{self, Settings};
use angzarr_store_sqlite::SqliteStore;
use futures::future::BoxFuture;
use prost::Message as _;
use uuid::Uuid;
use worker_ports::{ReadFailure, Record, RunRecords, Runner, WorkerName};

/// Where the record of a run lies, if the host keeps one for it.
pub type Where = Box<dyn Fn(&WorkerName, &str) -> Option<PathBuf> + Send + Sync>;

/// The records of the runs, as files.
pub struct FileRunRecords {
    at: Where,
}

impl FileRunRecords {
    pub fn new(at: Where) -> Self {
        Self { at }
    }
}

fn unreadable(why: impl std::fmt::Display) -> ReadFailure {
    ReadFailure::new(why.to_string())
}

/// Whether the build has a migration that the store's ledger has not finished: opening it for reading would bring it forward.
fn pending(ledger: &[angzarr_ports::AppliedMigration]) -> bool {
    SqliteStore::build_migrations().iter().any(|build| {
        !ledger
            .iter()
            .any(|applied| applied.version == build.version && applied.success)
    })
}

impl RunRecords for FileRunRecords {
    fn pages(
        &self,
        worker: &WorkerName,
        run: &str,
        runner: Runner,
    ) -> BoxFuture<'_, Result<Record, ReadFailure>> {
        let file = (self.at)(worker, run);
        let root = Uuid::from_bytes(worker_ports::run_root(run));
        Box::pin(async move {
            let Some(file) = file else {
                return Ok(Record::Absent);
            };
            // angzarr's own file system: the open names the file where it lies, and says none when there is none.
            let top = os::host().flavor().top().to_owned();
            let fs =
                file_system::Os::new(os::host(), std::path::Path::new(&top)).map_err(unreadable)?;
            if runner == Runner::Lives {
                // A look that migrates nothing, before an open that would.
                let ledger = connect::ledger_at(&fs, &file, &Settings::default())
                    .await
                    .map_err(unreadable)?;
                match ledger {
                    None => return Ok(Record::Absent),
                    Some(ledger) if pending(&ledger) => return Ok(Record::Behind),
                    Some(_) => {}
                }
            }
            let Some(connections) = connect::to_read(&fs, &file, &Settings::default())
                .await
                .map_err(unreadable)?
            else {
                return Ok(Record::Absent);
            };
            let store = SqliteStore::over(connections);
            let mut unit = store.begin_read().await.map_err(unreadable)?;
            let slice = unit
                .read(StreamRef::main("run", root), 0, None)
                .await
                .map_err(unreadable)?;
            Ok(Record::Pages(
                slice.pages.iter().map(EventPage::encode_to_vec).collect(),
            ))
        })
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
