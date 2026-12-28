//! A run's kept record, read by the daemon, read-only: of a run whose runner is gone, and of one whose runner lives and writes (what it kept is whole turns or none).

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;

use crate::ids::{failure, WorkerName};

failure!(
    /// A run's record could not be read.
    ReadFailure,
    "record-unreadable"
);

/// Whether the runner of the run whose record is read lives: the caller has it from the worker's lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    /// Gone: nobody writes the record, and a read may bring it forward to this build's form first, as an open of angzarr's store does.
    Gone,
    /// Lives, and has the record open as its one writer, in the form of the build it runs. A read never brings it forward: that
    /// would change a store under a program that has it open, which would refuse it at its next opening.
    Lives,
}

/// What a read of a run's record found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// No record of that run.
    Absent,
    /// The pages, in order, each as the store keeps it.
    Pages(Vec<Vec<u8>>),
    /// The record is in an older form than this build's and its runner lives: it was not opened, and nothing is known of it. What it
    /// holds is told to the daemon by its runner, later.
    Behind,
}

/// The pages of a run's record, as stored. What they mean is the run's domain's, decoded where it is known.
pub trait RunRecords: Send + Sync {
    /// The record of `run` of `worker`, pages in order, each as the store keeps it. Opens the record for reading only; of a runner that
    /// is gone it is brought forward first when it is older (as angzarr does at an open, behind its own lock, so that a runner that
    /// starts meanwhile and the read take turns); of one that lives never ([`Record::Behind`]).
    fn pages(
        &self,
        worker: &WorkerName,
        run: &str,
        runner: Runner,
    ) -> BoxFuture<'_, Result<Record, ReadFailure>>;
}

/// No record is read: a daemon whose host keeps none.
pub struct NoRecords;

impl RunRecords for NoRecords {
    fn pages(
        &self,
        _: &WorkerName,
        _: &str,
        _: Runner,
    ) -> BoxFuture<'_, Result<Record, ReadFailure>> {
        Box::pin(async { Ok(Record::Absent) })
    }
}
