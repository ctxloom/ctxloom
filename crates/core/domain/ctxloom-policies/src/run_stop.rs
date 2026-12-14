//! The run-stop policy: a session's close stops the run of the incarnation
//! that was open.
//!
//! Its command is keyed by the kernel from this policy's `NAME` and the
//! `SessionClosed` it answers, so a redelivery of the event asks nothing more.
//! The run accepts the stop whether or not it has been enqueued, and an ended
//! run has nothing to stop, so the run never refuses it.

use angzarr_embedded::markup::Outputs;
use runs::{run_root, RequestStop, Requester, RunRoot};
use sessions::SessionClosed;

use crate::domain::{
    AggregateRoot, Bug, CloseStopsRunPolicy, CloseStopsRunPolicySends, PolicyContext,
};

/// The reason and cause a stop for a close records, as the daemon's own close
/// records them.
const CLOSED: &str = "closed";

/// `SessionClosed` on a session → `RequestStop` on the run of its open
/// incarnation.
#[derive(Clone, Debug, Default)]
pub struct CloseStopsRun;

impl CloseStopsRunPolicy for CloseStopsRun {
    fn session_closed(
        &self,
        closed: &SessionClosed,
        ctx: &PolicyContext,
    ) -> Result<Outputs<CloseStopsRunPolicySends>, Bug> {
        let session = ctx.source_root().to_string();
        Ok(match stop_for(closed) {
            Some((incarnation, stop)) => {
                Outputs::new().send_to(RunRoot::of(run_root(&session, incarnation)), stop)
            }
            None => Outputs::new(),
        })
    }
}

/// The incarnation to stop and the stop it is owed: none when the close found
/// no incarnation open.
fn stop_for(closed: &SessionClosed) -> Option<(u32, RequestStop)> {
    closed.open_incarnation.map(|incarnation| {
        (
            incarnation,
            RequestStop {
                reason: CLOSED.to_string(),
                requester: closed.requester.as_ref().map(|by| Requester {
                    project_id: by.project_id.clone(),
                    session: by.session.clone(),
                }),
                cause: CLOSED.to_string(),
            },
        )
    })
}

#[cfg(test)]
#[path = "run_stop.test.rs"]
mod tests;
