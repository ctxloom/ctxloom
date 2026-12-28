//! A run's kept record, read by the daemon: of a run whose runner is gone, and of one whose runner lives and writes. The record is the SQLite file that the runner wrote its run's
//! stream to, alone in it. It is opened for reading only, on one connection made for the call and ended with it: nothing is written, no
//! migration is run and no lock of the runner's is taken. The record is in WAL, so a read waits on no writer and holds none up: a runner that
//! lives reads as it stands, the pages of the transactions that ended, whole, and nothing of one that is open.

use std::path::PathBuf;
use std::sync::Arc;

use angzarr_store_sqlite::connect::{self, Settings};
use angzarr_store_sqlite::sqlx::{self, Connection as _, Row as _};
use file_system::Fs;
use futures::future::BoxFuture;
use seat_ports::{ReadFailure, RunRecords, SeatName};

/// Where the record of a run lies, if the host keeps one for it.
pub type Where = Box<dyn Fn(&SeatName, &str) -> Option<PathBuf> + Send + Sync>;

/// The records of the runs, as files.
pub struct FileRunRecords {
    fs: Arc<dyn Fs>,
    at: Where,
}

impl FileRunRecords {
    pub fn new(fs: Arc<dyn Fs>, at: Where) -> Self {
        Self { fs, at }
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
        let fs = Arc::clone(&self.fs);
        let file = (self.at)(seat, run);
        Box::pin(async move {
            let Some(file) = file.filter(|f| fs.exists(f).unwrap_or(false)) else {
                return Ok(None);
            };
            let mut conn = connect::reading(&file, &Settings::default())
                .await
                .map_err(unreadable)?;
            let rows =
                sqlx::query("SELECT page FROM events WHERE domain = 'run' ORDER BY sequence")
                    .fetch_all(&mut conn)
                    .await
                    .map_err(unreadable)?;
            let _ = conn.close().await;
            Ok(Some(
                rows.iter()
                    .map(|row| row.get::<Vec<u8>, _>("page"))
                    .collect(),
            ))
        })
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
