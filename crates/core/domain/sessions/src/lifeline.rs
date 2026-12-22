//! The session's run lifeline (plan 3.1): the incarnation it owes, whether one
//! is open. There is no stop flag.
//!
//! What drives it (owner ruling 85): a mint owes the first incarnation, and
//! the run application tells the session when that run ends, however it ends
//! (`RecordIncarnationEnded`: `runner-exit`, `launch-failed`, `orphaned` and
//! the daemon's own causes), so no incarnation stays open. A later one is owed
//! by a resume (`ResumeSession`, owner ruling 115: `run --session`), by a
//! message to a hosted child with none open (`crate::daemon`), by a re-host or
//! a restart (`RehostSession`, `RequestRestart`), and by the end of a run that
//! was lost before its engine bound a conversation (a fresh start).

use crate::{Bug, RecordIncarnationEndedEmits};
use angzarr_embedded::Timestamp;

use crate::{
    live, IncarnationEnded, IncarnationOwed, LapseOwedLease, RecordIncarnationEnded, RehostGivenUp,
    RehostSession, RequestRestart, RestartOwed, ResumeSession, SessionEvent, SessionRejection,
    SessionReopened, SessionState,
};

/// The incarnation a mint owes: the first (owner ruling 2026-11-04, S5
/// review Q1 (b)).
pub(crate) fn first_owed(runtime: &str) -> IncarnationOwed {
    IncarnationOwed {
        incarnation: 1,
        reason: "first".to_string(),
        runtime: runtime.to_string(),
    }
}

/// Why an incarnation a resume owes is owed.
pub(crate) const RESUMED: &str = "resume";

/// What a resume records (owner ruling 115): the session's next incarnation
/// owed, after its reopen when it was closed (owner 2026-11-15: an explicit
/// resume reopens a closed session; a close is ctxloom's control of its
/// sessions, not the engine's conversation). Refused for a stream holding no session (a destroyed one: the
/// caller asks only for a claimed name), while an incarnation is open, before
/// the engine bound a native session, for another engine, and for another
/// workspace axis than the one it was minted on.
pub(crate) fn resumed(
    held: &SessionState,
    resume: &ResumeSession,
) -> Result<(Option<SessionReopened>, IncarnationOwed), SessionRejection> {
    let harp = || resume.harp.clone();
    if live(held).is_err() || held.removal.is_some() {
        return Err(SessionRejection::SessionDestroyed { harp: harp() });
    }
    if held.open_incarnation.is_some() {
        return Err(SessionRejection::SessionRunning { harp: harp() });
    }
    if !resume.engine.is_empty() && resume.engine != held.engine {
        return Err(SessionRejection::EngineMismatch {
            harp: harp(),
            engine: held.engine.clone(),
            asked: resume.engine.clone(),
        });
    }
    // A session from before its axis was recorded worked in the project.
    let workspace = held.workspace.as_str();
    if !resume.workspace.is_empty() && resume.workspace != workspace {
        return Err(SessionRejection::WorkspaceMismatch {
            harp: harp(),
            workspace: workspace.to_string(),
            asked: resume.workspace.clone(),
        });
    }
    if held.native_id.is_empty() {
        return Err(SessionRejection::NoNativeSession { harp: harp() });
    }
    let reopened = held.closed.then(|| SessionReopened {
        cause: RESUMED.to_string(),
    });
    Ok((
        reopened,
        IncarnationOwed {
            incarnation: held.incarnation + 1,
            reason: RESUMED.to_string(),
            runtime: held.runtime.clone(),
        },
    ))
}

/// Why an incarnation a re-host owes is owed, after its host was lost: the
/// one reason the re-host budget counts.
pub const REHOSTED: &str = "rehost";

/// Why an incarnation a draining daemon's hand-over owes is owed (s4-Q5):
/// never counted, never refused for the budget.
pub const DRAINED: &str = "drain";

/// Why an incarnation a restart owes is owed (step 10e Stage 2a): never
/// counted, never refused for the budget, as a drain's is not. The cause
/// the daemon ends the incarnation with (`restarted`) is the plan's.
pub const RESTARTED: &str = "restart";

/// How many re-hosts a child may have in the hour before a loss (S47).
pub const REHOST_BUDGET: u32 = 60;

/// The hour before a loss the re-host budget counts over, in seconds.
const REHOST_WINDOW_SECONDS: i64 = 3_600;

/// How many of the session's own re-hosts fall in the hour before its last
/// loss, both edges included; none before a first loss.
pub(crate) fn recent_rehosts(held: &SessionState) -> u32 {
    let Some(lost) = held.incarnation_lost_at else {
        return 0;
    };
    let window = (lost.seconds - REHOST_WINDOW_SECONDS)..=lost.seconds;
    let counted = held
        .rehosted_at
        .iter()
        .filter(|at| window.contains(&at.seconds))
        .count();
    u32::try_from(counted).unwrap_or(u32::MAX)
}

/// What a re-host records.
pub(crate) enum Rehosted {
    /// The child's next incarnation, owed.
    Owed(IncarnationOwed),
    /// The child given up: its budget is spent.
    GivenUp(RehostGivenUp),
    /// The loss was given up already: a second re-host of it records nothing.
    AlreadyGivenUp,
}

/// What a re-host records (T19, s4-Q9): the child's next incarnation owed,
/// for the cause it gives (`rehost`, the default, or `drain`), or, for a
/// `rehost` with [`REHOST_BUDGET`] or more re-hosts in its recent hour, the
/// child given up, once for the loss. Refused for a stream holding no
/// session, a closed one, one whose incarnation is open, and one whose
/// engine bound no native session.
pub(crate) fn rehosted(
    held: &SessionState,
    rehost: &RehostSession,
) -> Result<Rehosted, SessionRejection> {
    let held = live(held)?;
    let harp = || held.harp.clone();
    // Being destroyed, it holds no session to host again.
    if held.removal.is_some() {
        return Err(SessionRejection::NoSession);
    }
    if held.closed {
        return Err(SessionRejection::SessionClosed { harp: harp() });
    }
    if held.open_incarnation.is_some() {
        return Err(SessionRejection::SessionRunning { harp: harp() });
    }
    if held.native_id.is_empty() {
        return Err(SessionRejection::NoNativeSession { harp: harp() });
    }
    let cause = match rehost.cause.as_str() {
        "" => REHOSTED,
        cause => cause,
    };
    let recent = recent_rehosts(held);
    if ![DRAINED, RESTARTED].contains(&cause) && recent >= REHOST_BUDGET {
        if held.rehost_given_up == held.incarnation {
            return Ok(Rehosted::AlreadyGivenUp);
        }
        return Ok(Rehosted::GivenUp(RehostGivenUp {
            harp: harp(),
            limit: REHOST_BUDGET,
            recent,
            incarnation: held.incarnation,
            owner: held.owner.clone(),
        }));
    }
    Ok(Rehosted::Owed(IncarnationOwed {
        incarnation: held.incarnation + 1,
        reason: cause.to_string(),
        runtime: held.runtime.clone(),
    }))
}

/// What a restart request records (step 10e Stage 2a): the restart owed for
/// the open incarnation, none when one is owed already (a request while one
/// is owed records nothing, whatever its reason). Refused for a stream holding no session, a closed one, one
/// with no incarnation open and one whose engine bound no native session.
pub(crate) fn restart_requested(
    held: &SessionState,
    request: &RequestRestart,
) -> Result<Option<RestartOwed>, SessionRejection> {
    let held = live(held)?;
    let harp = || held.harp.clone();
    if held.closed {
        return Err(SessionRejection::SessionClosed { harp: harp() });
    }
    let Some(incarnation) = held.open_incarnation else {
        return Err(SessionRejection::NoRunToRestart { harp: harp() });
    };
    if held.native_id.is_empty() {
        return Err(SessionRejection::NoNativeSession { harp: harp() });
    }
    if held.restart_owed.is_some() {
        return Ok(None);
    }
    Ok(Some(RestartOwed {
        reason: request.reason,
        incarnation,
        note: request.note.clone(),
    }))
}

/// Go's idle reaper's terminal (`CauseIdleReaped`): an expected end that
/// leaves the session resumable and notices nobody.
const CAUSE_IDLE_REAPED: &str = "idle-reaped";

/// The start of the cause an incarnation ends with when a signal killed its
/// engine and no stop was asked for: `engine-killed:<signal number>`.
pub const CAUSE_ENGINE_KILLED: &str = "engine-killed";

/// The cause of an incarnation whose engine `signal` killed.
#[must_use]
pub fn engine_killed_cause(signal: i32) -> String {
    format!("{CAUSE_ENGINE_KILLED}:{signal}")
}

/// The signal that killed the engine of an incarnation that ended with `cause`.
#[must_use]
pub fn killed_by(cause: &str) -> Option<i32> {
    cause
        .strip_prefix(CAUSE_ENGINE_KILLED)?
        .strip_prefix(':')?
        .parse()
        .ok()
}

/// The ends that are for good: a stop and a close owe no run, whatever waits.
pub const ENDS_FOR_GOOD: [&str; 2] = ["stopped", "closed"];

/// The ends the plan re-hosts already (a host lost, a hand-over, a restart).
const REHOSTED_ENDS: [&str; 3] = [CAUSE_ORPHANED, "drained", "restarted"];

/// The cause a sweep ends a run with when its host was lost: the one loss an
/// unbound child is started fresh after.
pub const CAUSE_ORPHANED: &str = "orphaned";

/// Why an incarnation owed to an unbound child, after its host was lost, is
/// owed: it starts fresh (no native session to resume), and counts against
/// [`REHOST_BUDGET`] as a re-host does.
pub const FRESH: &str = "fresh";

/// Whether an incarnation owed for `reason` counts against the re-host budget.
fn counts_against_budget(reason: &str) -> bool {
    [REHOSTED, FRESH].contains(&reason)
}

/// What a run's end records: the end of the open incarnation, the parent to
/// be noticed of it (except for an idle reap, which is no death). An end for
/// an incarnation that is not the open one (already ended, or stale), or on a
/// stream holding no session, records nothing.
///
/// A LOST (`orphaned`) open child that never bound a native session has no
/// conversation to re-host, so it is started fresh: its next incarnation is
/// owed with its end, counted against the re-host budget, and its owner is
/// not noticed. Once the budget is spent the end alone is recorded and the
/// owner is noticed, once (the notice is keyed by the incarnation).
pub(crate) fn ended(
    held: &SessionState,
    end: &RecordIncarnationEnded,
) -> Result<RecordIncarnationEndedEmits, Bug> {
    let Some(end) = ending(held, end) else {
        return Ok(RecordIncarnationEndedEmits::none());
    };
    let mut events = RecordIncarnationEndedEmits::from(end.ended);
    if let Some(owed) = end.owed {
        events = events.and(owed);
    }
    Ok(events)
}

/// What an owed lease's lapse records: the end of the incarnation, `orphaned`,
/// as [`ended`] records it, unless the session has seen that incarnation's run
/// enqueued. Such a run is the run's to end (its end and its lease lapse), and
/// the lease's alarm, which the run's lease taken may not yet have cancelled
/// (they are on different streams, and nothing orders them), is refused.
/// Nothing for an incarnation that is not the open one, as an end of it.
pub(crate) fn lapsed(
    held: &SessionState,
    lapse: &LapseOwedLease,
) -> Result<Option<Ending>, SessionRejection> {
    if live(held).is_ok()
        && held.open_incarnation == Some(lapse.incarnation)
        && crate::wake::enqueued(held, lapse.incarnation)
    {
        return Err(SessionRejection::OwedLeaseRunEnqueued {
            harp: held.harp.clone(),
            incarnation: lapse.incarnation,
        });
    }
    Ok(ending(
        held,
        &RecordIncarnationEnded {
            incarnation: lapse.incarnation,
            cause: CAUSE_ORPHANED.to_string(),
            unfinished: Vec::new(),
            unfinished_messages: Vec::new(),
            failure: None,
        },
    ))
}

/// The events an incarnation's end records, in order.
pub(crate) struct Ending {
    pub(crate) ended: IncarnationEnded,
    pub(crate) owed: Option<IncarnationOwed>,
}

/// The end of the open incarnation as `end` tells it; none for an incarnation
/// that is not the open one, or on a stream holding no session.
fn ending(held: &SessionState, end: &RecordIncarnationEnded) -> Option<Ending> {
    if live(held).is_err() || held.open_incarnation != Some(end.incarnation) {
        return None;
    }
    // Every re-host the session holds counts: a loss prunes the ones older
    // than its hour when it is folded, so what is held was in the hour of the
    // previous loss. That is at least the count in this loss's hour.
    let spent = u32::try_from(held.rehosted_at.len()).unwrap_or(u32::MAX) >= REHOST_BUDGET;
    // What the ended run never handed its engine is owed a run again: the run
    // reports only messages never recorded fed, so the next incarnation (fresh,
    // or a re-host later) is handed each, on its run's enqueue, as a new
    // delivery, never a replay.
    let requeued = pending_again(held, &end.unfinished_messages, &end.unfinished);
    let hosted_child = held.owner.is_some() && !held.closed && held.removal.is_none();
    let fresh_loss = end.cause == CAUSE_ORPHANED && held.native_id.is_empty() && hosted_child;
    // Mail waiting owes a new run after every end but a stop or a close, a
    // failed launch included (R-mail-restart-launch-failed): a child with no
    // conversation is started fresh here, one with a conversation is
    // re-hosted by the plan (which gives it up at the budget). The ends the
    // plan re-hosts already, and a restart owed, are not owed twice.
    let mail_waiting = !held.unhanded.is_empty() || !requeued.is_empty();
    let retried = hosted_child
        && mail_waiting
        && held.restart_owed.is_none()
        && !ENDS_FOR_GOOD.contains(&end.cause.as_str())
        && !REHOSTED_ENDS.contains(&end.cause.as_str());
    let fresh = fresh_loss || (retried && held.native_id.is_empty());
    let starts_fresh = fresh && !spent;
    let retried_by_rehost = retried && !held.native_id.is_empty();
    // A retried end is silent to the owner, but for the first failed launch of the hour (no
    // start counted in it yet): a child that can never start must not stay silent for the whole
    // budget (R3). A crash that is retried stays silent.
    let silent = starts_fresh || retried_by_rehost;
    let first_failed_launch = end.cause == "launch-failed" && held.rehosted_at.is_empty();
    let ended = IncarnationEnded {
        incarnation: end.incarnation,
        cause: end.cause.clone(),
        notice_parent: end.cause != CAUSE_IDLE_REAPED && (!silent || first_failed_launch),
        harp: held.harp.clone(),
        owner: held.owner.clone(),
        engine: held.engine.clone(),
        closed_by: held.closed.then(|| held.closed_by.clone()).flatten(),
        close_cause: held
            .closed
            .then(|| held.closed_cause.clone())
            .filter(|cause| !cause.is_empty()),
        failure: end.failure.clone(),
        requeued,
    };
    let owed = starts_fresh.then(|| IncarnationOwed {
        incarnation: end.incarnation + 1,
        reason: FRESH.to_string(),
        runtime: held.runtime.clone(),
    });
    Some(Ending { ended, owed })
}

/// The messages of `unfinished` not already owed a run, in order and without
/// repeats, each as it was sent (`messages`); an id `messages` does not name is a
/// wake from the user.
fn pending_again(
    held: &SessionState,
    messages: &[crate::UnhandedMessage],
    unfinished: &[String],
) -> Vec<crate::UnhandedMessage> {
    let mut owed: Vec<crate::UnhandedMessage> = Vec::new();
    let named = messages.iter().map(|m| m.message_id.clone());
    for id in named.chain(unfinished.iter().cloned()) {
        let taken = held.unhanded.iter().any(|held| held.message_id == id)
            || owed.iter().any(|owed| owed.message_id == id);
        if taken {
            continue;
        }
        owed.push(
            messages
                .iter()
                .find(|m| m.message_id == id)
                .cloned()
                .unwrap_or(crate::UnhandedMessage {
                    message_id: id,
                    delivery: crate::Delivery::Wake,
                    sender: None,
                    retry: false,
                }),
        );
    }
    owed
}

/// Fold a lifeline event: the incarnation owed, and its end.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent, recorded_at: Timestamp) {
    match event {
        // The next incarnation owed closes a restart owed.
        SessionEvent::IncarnationOwed(owed) => {
            state.incarnation = owed.incarnation;
            state.open_incarnation = Some(owed.incarnation);
            state.run_enqueued = None;
            state.restart_owed = None;
            if counts_against_budget(&owed.reason) {
                state.rehosted_at.push(recorded_at);
            }
        }
        SessionEvent::RestartOwed(owed) => state.restart_owed = Some(owed.clone()),
        SessionEvent::RehostGivenUp(given_up) => state.rehost_given_up = given_up.incarnation,
        SessionEvent::IncarnationEnded(ended) => {
            // What the run never answered is pending again; it stays among the
            // messages the session has taken.
            for message in &ended.requeued {
                crate::wake::unhand(
                    state,
                    &message.message_id,
                    message.delivery,
                    message.sender.as_ref(),
                    message.retry,
                );
            }
            state.open_incarnation = None;
            state.run_enqueued = None;
            state.incarnation_lost_at = Some(recorded_at);
            // Only the window `recent_rehosts` counts back from this loss can
            // matter again, so a long-lived session holds no older re-host.
            let earliest = recorded_at.seconds - REHOST_WINDOW_SECONDS;
            state.rehosted_at.retain(|at| at.seconds >= earliest);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "lifeline.test.rs"]
mod tests;
