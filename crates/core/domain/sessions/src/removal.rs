//! A session's removal on the session's own stream (ruling "Homes": removal
//! lives on the Session aggregate): judged on the evidence the daemon
//! gathered, intended under the request id with its steps listed, each step
//! recorded done. The LAST step purges the session's stream, so the removal
//! ends with the record of it and nothing is recorded after it; a retry of a
//! removal still open resumes at the first step not done.
//!
//! These are the decisions and the fold only. The code that destroys
//! event-store history (the purge step, the verbs, the RPCs) is the `purge`
//! build's, in sessions-application and daemon-api.

use angzarr_embedded::markup::Context;
use angzarr_embedded::WireError;

use crate::{
    RecordRemovalStepDone, RemovalEvidence, RemovalStepDone, RemoveSession, SessionEvent,
    SessionRejection, SessionRemovalIntended, SessionState,
};

/// A session removal's steps, in order (O2, step 10b U9): its worktrees
/// reclaimed, its directory and its lock renamed into the ctxloom home's
/// trash, its trash slot removed, its event streams purged. The purge is
/// last because it destroys the stream that records the removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalStep {
    /// Its worktrees reclaimed (files).
    Worktrees,
    /// Its directory and lock renamed into the trash (files).
    Trash,
    /// Its trash slot removed (files).
    PurgeTrash,
    /// Its event streams purged: the one step that destroys event-store
    /// history, and the one that ends the record of the removal.
    PurgeStreams,
}

impl RemovalStep {
    /// Every step, in the order a removal runs them.
    pub const ALL: [RemovalStep; 4] = [
        RemovalStep::Worktrees,
        RemovalStep::Trash,
        RemovalStep::PurgeTrash,
        RemovalStep::PurgeStreams,
    ];

    /// The word the removal's intent records the step under.
    pub const fn word(self) -> &'static str {
        match self {
            RemovalStep::Worktrees => "worktrees",
            RemovalStep::Trash => "trash",
            RemovalStep::PurgeTrash => "purge_trash",
            RemovalStep::PurgeStreams => "purge",
        }
    }

    /// Whether the step's own completion can be recorded: not the purge,
    /// which destroys the stream the record would go on.
    pub const fn is_recorded(self) -> bool {
        !matches!(self, RemovalStep::PurgeStreams)
    }
}

/// Why a session's removal is refused on `evidence`, if it is: its lock
/// does not prove its owner ended (unless `even_if_live`), its held lock
/// keeps its directory from being moved (D18: the evidence names it only
/// on Windows, so `even_if_live` cannot pass it), it is kept, it
/// ended within the transcript retention, or a worktree keeps it. The one
/// judgement `RemoveSession`'s decide and a removal's preview share.
pub fn removal_refused(evidence: &RemovalEvidence, even_if_live: bool) -> Option<SessionRejection> {
    let harp = evidence.harp.clone();
    if !evidence.ended && !even_if_live {
        return Some(SessionRejection::SessionLive {
            harp,
            reason: evidence.not_ended.clone(),
        });
    }
    if evidence.kept {
        return Some(SessionRejection::SessionKept { harp });
    }
    if !evidence.retained.is_empty() {
        return Some(SessionRejection::WithinRetention {
            harp,
            detail: evidence.retained.clone(),
        });
    }
    if evidence.spared + evidence.skipped > 0 {
        return Some(SessionRejection::KeepsSession {
            harp,
            spared: evidence.spared,
            skipped: evidence.skipped,
        });
    }
    None
}

/// Why a removal is refused while the session has an incarnation open.
pub(crate) const INCARNATION_OPEN: &str = "its run is open: the owner is alive and running";

/// The removal `request_id` of `harp`, intended.
fn intended(request_id: String, harp: String) -> SessionRemovalIntended {
    SessionRemovalIntended {
        request_id,
        harp,
        steps: RemovalStep::ALL
            .map(|step| step.word().to_string())
            .to_vec(),
    }
}

/// The request id the command `ctx` carries: its command id.
fn request_of(ctx: &Context) -> String {
    ctx.command
        .command_id
        .as_ref()
        .and_then(|id| uuid::Uuid::from_slice(&id.value).ok())
        .map(|id| id.to_string())
        .unwrap_or_default()
}

/// `RemoveSession` decided on the session `state`: refused where there is no
/// such session or its evidence refuses; nothing while a removal is open (a
/// retry resumes it, never judged again); else the removal intended under
/// the command's id, its steps listed.
pub(crate) fn decide(
    state: &SessionState,
    cmd: RemoveSession,
    ctx: &Context,
) -> Result<Option<SessionRemovalIntended>, SessionRejection> {
    if state.harp.is_empty() {
        return Err(SessionRejection::NoSession);
    }
    if state.removal.is_some() {
        return Ok(None);
    }
    // The stream's own answer, which the evidence gathered from the board may have
    // outrun: an incarnation open (a resume committed since) is a session running.
    if state.open_incarnation.is_some() && !cmd.even_if_live {
        return Err(SessionRejection::SessionLive {
            harp: cmd.harp,
            reason: INCARNATION_OPEN.to_string(),
        });
    }
    if let Some(rejection) = removal_refused(&cmd.evidence, cmd.even_if_live) {
        return Err(rejection);
    }
    Ok(Some(intended(request_of(ctx), cmd.harp)))
}

/// A removal's next step done, recorded for an open removal at that step,
/// nothing otherwise (a redelivery, a step out of order).
pub(crate) fn step_done(
    state: &SessionState,
    fact: RecordRemovalStepDone,
) -> Option<RemovalStepDone> {
    state
        .removal
        .as_ref()
        .filter(|open| open.request_id == fact.request_id && open.done == fact.step)
        .map(|_| RemovalStepDone {
            request_id: fact.request_id,
            step: fact.step,
        })
}

/// Fold a removal event into the session `state`: an intent opens the
/// removal; a step done advances it, and the last closes it.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent) {
    match event {
        SessionEvent::SessionRemovalIntended(intended) => {
            state.removal = Some(OpenRemoval {
                request_id: intended.request_id.clone(),
                harp: intended.harp.clone(),
                steps: intended.steps.clone(),
                done: 0,
            });
        }
        SessionEvent::RemovalStepDone(done) => {
            let finished = state
                .removal
                .as_mut()
                .filter(|open| open.request_id == done.request_id)
                .is_some_and(|open| {
                    open.done = open.done.max(done.step + 1);
                    open.done as usize >= open.steps.len()
                });
            if finished {
                state.removal = None;
            }
        }
        _ => {}
    }
}

/// A removal intended and not yet done, in the domain's form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRemoval {
    pub request_id: String,
    pub harp: String,
    pub steps: Vec<String>,
    /// How many steps are done.
    pub done: u32,
}

impl From<OpenRemoval> for sessions_proto::v1::OpenRemoval {
    fn from(value: OpenRemoval) -> Self {
        sessions_proto::v1::OpenRemoval {
            request_id: value.request_id,
            harp: value.harp,
            steps: value.steps,
            done: value.done,
        }
    }
}

impl TryFrom<sessions_proto::v1::OpenRemoval> for OpenRemoval {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::OpenRemoval) -> Result<Self, WireError> {
        Ok(OpenRemoval {
            request_id: value.request_id,
            harp: value.harp,
            steps: value.steps,
            done: value.done,
        })
    }
}

#[cfg(test)]
#[path = "removal.test.rs"]
mod tests;
