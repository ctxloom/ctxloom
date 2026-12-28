//! A run's kept record, read by the daemon: of a run whose runner is gone, and of one whose runner lives and writes. The record is the SQLite
//! file that the runner wrote its run's stream to, alone in it. It is read through angzarr's own store, opened for reading
//! (`connect::to_read`) on connections made for the call and ended with it: nothing is written but what angzarr's open does to a store it
//! brings forward, and no lock of the runner's is taken. The record is in WAL, so a read waits on no writer and holds none up: a runner
//! that lives reads as it stands, the pages of the transactions that ended, whole, and nothing of one that is open.

use std::path::PathBuf;

use angzarr_embedded::angzarr_proto::v1::EventPage;
use angzarr_embedded_host::{file_system, os};
use angzarr_ports::{ReadStore as _, ReadUnit as _, StreamRef};
use angzarr_store_sqlite::connect::{self, Settings};
use angzarr_store_sqlite::SqliteStore;
use futures::future::BoxFuture;
use prost::Message as _;
use seat_ports::{ReadFailure, RunRecords, SeatName};
use uuid::Uuid;

/// Where the record of a run lies, if the host keeps one for it.
pub type Where = Box<dyn Fn(&SeatName, &str) -> Option<PathBuf> + Send + Sync>;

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

impl RunRecords for FileRunRecords {
    fn pages(
        &self,
        seat: &SeatName,
        run: &str,
    ) -> BoxFuture<'_, Result<Option<Vec<Vec<u8>>>, ReadFailure>> {
        let file = (self.at)(seat, run);
        let root = Uuid::from_bytes(seat_ports::run_root(run));
        Box::pin(async move {
            let Some(file) = file else {
                return Ok(None);
            };
            // angzarr's own file system: the open names the file where it lies, and says none when there is none.
            let top = os::host().flavor().top().to_owned();
            let fs =
                file_system::Os::new(os::host(), std::path::Path::new(&top)).map_err(unreadable)?;
            let Some(connections) = connect::to_read(&fs, &file, &Settings::default())
                .await
                .map_err(unreadable)?
            else {
                return Ok(None);
            };
            let store = SqliteStore::over(connections);
            let mut unit = store.begin_read().await.map_err(unreadable)?;
            let slice = unit
                .read(StreamRef::main("run", root), 0, None)
                .await
                .map_err(unreadable)?;
            Ok(Some(
                slice.pages.iter().map(EventPage::encode_to_vec).collect(),
            ))
        })
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
