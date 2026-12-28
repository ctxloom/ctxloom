//! A run's kept record, read by the daemon, read-only: of a run whose runner is gone, and of one whose runner lives and writes (what it kept is whole turns or none).

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;

use crate::ids::{failure, SeatName};

failure!(
    /// A run's record could not be read.
    ReadFailure,
    "record-unreadable"
);

/// The pages of a run's record, as stored. What they mean is the run's domain's, decoded where it is known.
pub trait RunRecords: Send + Sync {
    /// The pages of the record of `run` of `seat` in order, each as the store keeps it; `None` when there is no record of that run.
    /// Opens the record for reading only and changes nothing, and neither waits on a runner that writes nor holds it up: it shows the pages of the
    /// transactions that ended, whole.
    fn pages(
        &self,
        seat: &SeatName,
        run: &str,
    ) -> BoxFuture<'_, Result<Option<Vec<Vec<u8>>>, ReadFailure>>;
}

/// No record is read: a daemon whose host keeps none.
pub struct NoRecords;

impl RunRecords for NoRecords {
    fn pages(
        &self,
        _: &SeatName,
        _: &str,
    ) -> BoxFuture<'_, Result<Option<Vec<Vec<u8>>>, ReadFailure>> {
        Box::pin(async { Ok(None) })
    }
}
