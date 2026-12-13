//! The run-end policy: a run's end becomes the end of its session's
//! incarnation.
//!
//! `RunEnded` names its session, its incarnation, the stop cause the run
//! recorded and the messages of the turns it never completed, so the policy
//! reads nothing. Its fact is keyed by the kernel from this policy's `NAME`
//! and the `RunEnded` it answers, so a redelivery (a resume after a crash
//! between the two records) is a DUPLICATE and an end recorded already is
//! recorded once. The session records the end of its OPEN incarnation only,
//! so an end for any other records nothing.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{EndCause, RunAggregate, RunEnded, RunEvent};
use sessions::{parse_id, RecordIncarnationEnded, SessionAggregate};

/// `RunEnded` on a run → `RecordIncarnationEnded` on its session.
pub(crate) struct RunEndToIncarnationEnd;

impl Policy for RunEndToIncarnationEnd {
    const NAME: &'static str = "ctxloom-policies::run_end";
    type Source = RunAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let RunEvent::RunEnded(ended) = RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(told(&ended).map(|(root, fact)| Commands::none().fact(root, fact)))
    }
}

/// The session's stream and the end it is told, none for a run whose session
/// or incarnation the end does not name (a run recorded before it did).
fn told(ended: &RunEnded) -> Option<(Uuid, RecordIncarnationEnded)> {
    let session = parse_id(&ended.session).ok()?;
    // A lease's lapse is followed up by the daemon, from the board, which
    // ends the incarnation after the turns and the checkout it lets go.
    let lapsed = ended.detail == runs::LEASE_EXPIRED;
    (ended.incarnation > 0 && !lapsed).then(|| {
        (
            Uuid::from_bytes(*session.as_bytes()),
            RecordIncarnationEnded {
                incarnation: ended.incarnation,
                cause: cause_of(ended).to_string(),
                unfinished: ended.unfinished.clone(),
                unfinished_messages: ended.unfinished_messages.iter().map(handed_back).collect(),
            },
        )
    })
}

/// A message the run owes again, as the session holds it: with its delivery
/// and its sender.
fn handed_back(owed: &runs::OwedMessage) -> sessions::UnhandedMessage {
    sessions::UnhandedMessage {
        message_id: owed.message_id.clone(),
        delivery: crate::message_turn::session_delivery(owed.delivery),
        sender: owed
            .requester
            .as_ref()
            .map(|requester| sessions::SessionRef {
                project_id: requester.project_id.clone(),
                session: requester.session.clone(),
            }),
    }
}

// The causes a session's incarnation ends with: `plan` reads them.
const CLOSED: &str = "closed";
const STOPPED: &str = "stopped";
const DRAINED: &str = "drained";
const RESTARTED: &str = "restarted";
const RUNNER_EXIT: &str = "runner-exit";
const LAUNCH_FAILED: &str = "launch-failed";
const ORPHANED: &str = "orphaned";
const IDLE_REAPED: &str = "idle-reaped";

/// Why the incarnation ended: the reason the run recorded for asking it to
/// stop, else how the run itself ended.
fn cause_of(ended: &RunEnded) -> &'static str {
    match ended.stop_cause.as_str() {
        CLOSED => return CLOSED,
        STOPPED => return STOPPED,
        DRAINED => return DRAINED,
        RESTARTED => return RESTARTED,
        _ => {}
    }
    match ended.cause {
        EndCause::Stopped => STOPPED,
        EndCause::RunnerLoss | EndCause::LaunchOrphaned => ORPHANED,
        EndCause::LaunchFailed => LAUNCH_FAILED,
        EndCause::IdleReaped => IDLE_REAPED,
        EndCause::Drained | EndCause::DrainInterrupted => DRAINED,
        EndCause::RunnerExit => RUNNER_EXIT,
    }
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(RunEndToIncarnationEnd)
        .expect("the run-end policy registers once");
}

#[cfg(test)]
#[path = "run_end.test.rs"]
mod tests;
