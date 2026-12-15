//! The facts the runner has not yet had the daemon record, held in the order they happened.
//! A `Record` that fails for a reason a resend can mend leaves its fact at the front, and the
//! facts after it wait behind it: order is the stream's order. The daemon keys a fact by its
//! id, so a resend of one it has is answered a duplicate, which is a success. This is the
//! runner's own private state; nothing else reads it.

use std::collections::VecDeque;
use std::future::Future;

use daemon_proto::runner::{RecordRequest, RecordResponse};
use run_ports::{is_mendable, Infrastructure};
use tonic::{Code, Status};

/// Where one [`Held::pass`] left the held facts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// Every fact held was recorded or dropped.
    Empty,
    /// A fact could not be recorded yet, and it and those behind it are held.
    Holding,
}

/// The facts waiting to be recorded, oldest first.
#[derive(Default)]
pub(crate) struct Held(VecDeque<RecordRequest>);

/// Whether sending the same fact again can come to a different answer: the shared retry rule
/// ([`run_ports::is_mendable`]), and, the runner's own addition, an attach key the daemon does
/// not know. That is held, not dropped: a daemon back from a restart is dialled again with a
/// new one, and the fact is still owed.
fn mendable(code: Code) -> bool {
    let status = code as i32;
    is_mendable(status)
        || Infrastructure::read(status, &[]) == Some(Infrastructure::Unauthenticated)
}

impl Held {
    /// `request` joins the facts waiting, behind those already there.
    pub(crate) fn hold(&mut self, request: RecordRequest) {
        self.0.push_back(request);
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Send the held facts through `record`, oldest first, until one fails in a way a resend
    /// may mend (it stays at the front) or none are left. A fact the daemon refuses for good
    /// is said, with its code, through `say`, and dropped.
    pub(crate) async fn pass<F, Fut>(&mut self, mut record: F, mut say: impl FnMut(String)) -> Pass
    where
        F: FnMut(RecordRequest) -> Fut,
        Fut: Future<Output = Result<RecordResponse, Status>>,
    {
        while let Some(request) = self.0.front() {
            match record(request.clone()).await {
                Ok(_) => {}
                Err(status) if mendable(status.code()) => return Pass::Holding,
                Err(status) => say(format!(
                    "dropped, the daemon refused it ({:?}): {}: {}",
                    status.code(),
                    request.fact_id,
                    status.message()
                )),
            }
            self.0.pop_front();
        }
        Pass::Empty
    }
}

#[cfg(test)]
#[path = "held.test.rs"]
mod tests;
