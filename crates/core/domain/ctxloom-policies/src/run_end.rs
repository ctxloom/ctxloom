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

use angzarr_embedded::markup::Outputs;
use angzarr_embedded::v1::Uuid;
use runs::{EndCause, RunEnded};
use sessions::{parse_id, RecordIncarnationEnded, SessionRoot};

use crate::domain::{
    AggregateRoot, Bug, PolicyContext, RunEndToIncarnationEndPolicy,
    RunEndToIncarnationEndPolicySends,
};

/// `RunEnded` on a run → `RecordIncarnationEnded` on its session.
#[derive(Clone, Debug, Default)]
pub struct RunEndToIncarnationEnd;

impl RunEndToIncarnationEndPolicy for RunEndToIncarnationEnd {
    fn run_ended(
        &self,
        ended: &RunEnded,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<RunEndToIncarnationEndPolicySends>, Bug> {
        Ok(match told(ended) {
            Some((root, fact)) => Outputs::new().send_to(SessionRoot::of(root), fact),
            None => Outputs::new(),
        })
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
                cause: cause_of(ended),
                unfinished: ended.unfinished.clone(),
                unfinished_messages: ended.unfinished_messages.iter().map(handed_back).collect(),
                failure: None,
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
        retry: owed.retry,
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
fn cause_of(ended: &RunEnded) -> String {
    match ended.stop_cause.as_str() {
        CLOSED => return CLOSED.to_string(),
        STOPPED => return STOPPED.to_string(),
        DRAINED => return DRAINED.to_string(),
        RESTARTED => return RESTARTED.to_string(),
        _ => {}
    }
    // An engine a signal killed that no stop was asked of and no host
    // diagnosed (R-run-end-signal): the cause names the signal.
    let diagnosed = !ended.code.is_empty() || ended.exit_status != 0;
    if let Some(signal) = ended.exit_signal.filter(|_| !diagnosed) {
        return sessions::engine_killed_cause(signal);
    }
    match ended.cause {
        EndCause::Stopped => STOPPED.to_string(),
        EndCause::RunnerLoss | EndCause::LaunchOrphaned => ORPHANED.to_string(),
        EndCause::LaunchFailed => LAUNCH_FAILED.to_string(),
        EndCause::IdleReaped => IDLE_REAPED.to_string(),
        EndCause::Drained | EndCause::DrainInterrupted => DRAINED.to_string(),
        EndCause::RunnerExit => RUNNER_EXIT.to_string(),
    }
}

#[cfg(test)]
#[path = "run_end.test.rs"]
mod tests;
