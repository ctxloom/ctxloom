//! The run-stop policy: a session's close stops the run of the incarnation
//! that was open.
//!
//! Its command is keyed by the kernel from this policy's `NAME` and the
//! `SessionClosed` it answers, so a redelivery of the event asks nothing more.
//! The run accepts the stop whether or not it has been enqueued, and an ended
//! run has nothing to stop, so the run never refuses it.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{no_refusal_handler, Commands, Policy, PolicyContext, Refused};
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{run_root, RequestStop, Requester, RunAggregate};
use sessions::{SessionAggregate, SessionClosed, SessionEvent};

/// The reason and cause a stop for a close records, as the daemon's own close
/// records them.
const CLOSED: &str = "closed";

/// `SessionClosed` on a session → `RequestStop` on the run of its open
/// incarnation.
pub(crate) struct CloseStopsRun;

impl Policy for CloseStopsRun {
    const NAME: &'static str = "ctxloom-policies::close_stops_run";
    type Source = SessionAggregate;
    type Target = RunAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<RunAggregate>>, Report> {
        let SessionEvent::SessionClosed(closed) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let session = ctx.source_root().to_string();
        Ok(stop_for(&closed)
            .map(|(incarnation, stop)| Commands::none().to(run_root(&session, incarnation), stop)))
    }

    fn on_refused(&self, refused: &Refused) -> Result<Any, Report> {
        Err(no_refusal_handler(refused))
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

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(CloseStopsRun)
        .expect("the close-stops-run policy registers once");
}

#[cfg(test)]
#[path = "run_stop.test.rs"]
mod tests;
