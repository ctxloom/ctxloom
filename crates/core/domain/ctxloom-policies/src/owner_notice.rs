//! The owner-notice policies: a child's run ended, or a turn it was given
//! messages for ended, so its owner is sent a wake saying so.
//!
//! The message id is the key, and it is derived from the event alone:
//! `notice:<child>:<incarnation>` for a run's end and
//! `notice:<child>:<run>:<turn>` for a turn's. The session dedupes a repeated
//! message id, so a replay, a catch-up or a resend of the event records no
//! second `MessageSent`: the owner's LLM is told once (rule 6), the
//! session's `MessageSent` being the keyed fact recorded first.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::{RunEvent, TurnCompletedRecorded, TurnFailedRecorded, TurnInterrupted};
use sessions::{
    parse_id, ChildTurn, Delivery, IncarnationEnded, SendMessage, SessionRef, SessionRoot,
};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, OwnerNoticePolicy, OwnerNoticePolicyCommand, OwnerNoticePolicyRefusal,
    OwnerNoticePolicyRefusalSends, OwnerNoticePolicySends, OwnerTurnNoticePolicy,
    OwnerTurnNoticePolicyCommand, OwnerTurnNoticePolicyRefusal, OwnerTurnNoticePolicyRefusalSends,
    OwnerTurnNoticePolicySends, PolicyContext,
};

/// The start of the id of a notice the policy sends.
const NOTICE_PREFIX: &str = "notice:";

/// The cause a `TurnInterrupted` records for an interrupt message (the others
/// are the run's stop: `closed`, `stopped`, `drained`).
const INTERRUPTED: &str = "interrupted";

/// Ends no owner is told of: the run's host was lost or the daemon ended it
/// to hand it over or restart it, and a re-host continues the child.
const SILENT_CAUSES: [&str; 3] = ["orphaned", "drained", "restarted"];

/// `IncarnationEnded` on a child → `SendMessage` to its owner.
#[derive(Clone, Debug, Default)]
pub struct OwnerNotice;

impl OwnerNoticePolicy for OwnerNotice {
    fn incarnation_ended(
        &self,
        ended: &IncarnationEnded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwnerNoticePolicySends>, Bug> {
        let child = ctx.source_root().to_string();
        Ok(match notice(&child, ended) {
            Some((owner, message)) => Outputs::new().send_to(SessionRoot::of(owner), message),
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        _command: OwnerNoticePolicyCommand,
        refusal: OwnerNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<OwnerNoticePolicyRefusalSends>, Bug> {
        // An owner closed before its child's run ended is told nothing: a
        // closed session takes no message, and no one is owed the news.
        if let OwnerNoticePolicyRefusal::SessionIsClosed(_) = refusal {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            OwnerNoticePolicyRefusal::NoSession(_) => "NoSession",
            OwnerNoticePolicyRefusal::SessionIsClosed(_) => "SessionIsClosed",
            OwnerNoticePolicyRefusal::NotOwner(_) => "NotOwner",
            OwnerNoticePolicyRefusal::DeliveryUnsupported(_) => "DeliveryUnsupported",
            OwnerNoticePolicyRefusal::SessionNotWakeable(_) => "SessionNotWakeable",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SendMessage")
            .arg("refusal", refusal))
    }
}

/// The owner's stream and the notice it is owed for `child`'s `ended`
/// incarnation; none when the end is not to be told: no owner (a top-level
/// session), `notice_parent` false, or a silent cause.
fn notice(child: &str, ended: &IncarnationEnded) -> Option<(Uuid, SendMessage)> {
    let owner: &SessionRef = ended.owner.as_ref()?;
    // A close its own owner asked for is no news to the owner.
    if !ended.notice_parent
        || SILENT_CAUSES.contains(&ended.cause.as_str())
        || ended.closed_by.as_ref() == Some(owner)
    {
        return None;
    }
    let key = format!("{NOTICE_PREFIX}{child}:{}", ended.incarnation);
    // A close the daemon made for a quiet session is named, so its owner
    // reads why the child went.
    let why = match ended.close_cause.as_deref() {
        Some(sessions::CAUSE_IDLE) => format!(" ({})", sessions::CAUSE_IDLE),
        _ => String::new(),
    };
    let text = format!(
        "child {} ended its run {}: {}{why}",
        ended.harp, ended.incarnation, ended.cause
    );
    addressed(&owner.session, key, text, None)
}

/// A wake to the session `owner` carrying `text` under the message id `key`,
/// none when `owner` names no session stream. `notice_of` names the turn it
/// tells of, when it tells of one: the owner's session records it as nothing
/// when that turn already sent it a message. Recorded even for an owner that takes no
/// wake (`record_unwakeable`), as the daemon's notices are.
fn addressed(
    owner: &str,
    key: String,
    text: String,
    notice_of: Option<ChildTurn>,
) -> Option<(Uuid, SendMessage)> {
    let root = Uuid::from_bytes(*parse_id(owner).ok()?.as_bytes());
    Some((
        root,
        SendMessage {
            message_id: key,
            delivery: Delivery::Wake,
            text,
            requester: None,
            in_reply_to: None,
            record_unwakeable: true,
            sender_turn: None,
            notice_of,
        },
    ))
}

/// A turn-end event on a child's run → `SendMessage` to its owner.
#[derive(Clone, Debug, Default)]
pub struct OwnerTurnNotice;

impl OwnerTurnNotice {
    /// The owner's notice for `event`, a turn's end on the run `ctx` names.
    fn told(
        ctx: &PolicyContext,
        event: RunEvent,
    ) -> Result<Outputs<OwnerTurnNoticePolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        Ok(match turn_notice(&run, &event) {
            Some((owner, message)) => Outputs::new().send_to(SessionRoot::of(owner), message),
            None => Outputs::new(),
        })
    }
}

impl OwnerTurnNoticePolicy for OwnerTurnNotice {
    fn turn_completed_recorded(
        &self,
        event: &TurnCompletedRecorded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwnerTurnNoticePolicySends>, Bug> {
        Self::told(ctx, RunEvent::TurnCompletedRecorded(event.clone()))
    }

    fn turn_failed_recorded(
        &self,
        event: &TurnFailedRecorded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwnerTurnNoticePolicySends>, Bug> {
        Self::told(ctx, RunEvent::TurnFailedRecorded(event.clone()))
    }

    fn turn_interrupted(
        &self,
        event: &TurnInterrupted,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwnerTurnNoticePolicySends>, Bug> {
        Self::told(ctx, RunEvent::TurnInterrupted(event.clone()))
    }

    fn refused(
        &self,
        _command: OwnerTurnNoticePolicyCommand,
        refusal: OwnerTurnNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<OwnerTurnNoticePolicyRefusalSends>, Bug> {
        // An owner closed before its child's run ended is told nothing: a
        // closed session takes no message, and no one is owed the news.
        if let OwnerTurnNoticePolicyRefusal::SessionIsClosed(_) = refusal {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            OwnerTurnNoticePolicyRefusal::NoSession(_) => "NoSession",
            OwnerTurnNoticePolicyRefusal::SessionIsClosed(_) => "SessionIsClosed",
            OwnerTurnNoticePolicyRefusal::NotOwner(_) => "NotOwner",
            OwnerTurnNoticePolicyRefusal::DeliveryUnsupported(_) => "DeliveryUnsupported",
            OwnerTurnNoticePolicyRefusal::SessionNotWakeable(_) => "SessionNotWakeable",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SendMessage")
            .arg("refusal", refusal))
    }
}

/// The owner's stream and the notice it is owed for the turn `event` ended on
/// run `run`; none when the turn tells the owner nothing: no owner, no message
/// it was given, a turn cut by the run's stop (told as the run's end), the
/// owner's own interrupt, or an event that is no turn's end.
fn turn_notice(run: &str, event: &RunEvent) -> Option<(Uuid, SendMessage)> {
    let (session, turn, incarnation, ids, owner, harp, how) = match event {
        RunEvent::TurnCompletedRecorded(done) => (
            &done.session,
            done.turn,
            done.incarnation,
            &done.message_ids,
            &done.owner,
            &done.harp,
            "finished",
        ),
        RunEvent::TurnFailedRecorded(failed) => (
            &failed.session,
            failed.turn,
            failed.incarnation,
            &failed.message_ids,
            &failed.owner,
            &failed.harp,
            "failed",
        ),
        RunEvent::TurnInterrupted(cut) if !cut.message_ids.is_empty() => {
            return addressed(
                &cut.owner.as_ref()?.session,
                turn_key(&cut.session, run, cut.turn),
                interrupted_line(cut)?,
                Some(of_turn(&cut.session, cut.incarnation, cut.turn)),
            );
        }
        _ => return None,
    };
    if ids.is_empty() {
        return None;
    }
    addressed(
        &owner.as_ref()?.session,
        turn_key(session, run, turn),
        format!("child {harp} {how} its turn for {}", ids.join(", ")),
        Some(of_turn(session, incarnation, turn)),
    )
}

/// The turn of `session`'s run `incarnation` a notice tells of.
fn of_turn(session: &str, incarnation: u32, turn: u64) -> ChildTurn {
    ChildTurn {
        session: session.to_string(),
        incarnation,
        turn,
    }
}

/// The key of the notice of turn `turn` of `run`, a run of `child`.
fn turn_key(child: &str, run: &str, turn: u64) -> String {
    format!("{NOTICE_PREFIX}{child}:{run}:{turn}")
}

/// The one line an owner is told of a turn cut on purpose, or none: its own
/// interrupt is no news, and a close, stop or drain is told as the run's end.
/// The engine's output is never in it. The interrupter is named by its
/// session id, the run holding no harp for it; the user, when none asked.
fn interrupted_line(cut: &runs::TurnInterrupted) -> Option<String> {
    let owner = cut.owner.as_ref()?;
    if cut.cause != INTERRUPTED || cut.requester.as_ref() == Some(owner) {
        return None;
    }
    let who = cut
        .requester
        .as_ref()
        .map_or("the user", |by| by.session.as_str());
    Some(format!(
        "child {}'s turn was interrupted by {who}",
        cut.harp
    ))
}

#[cfg(test)]
#[path = "owner_notice.test.rs"]
mod tests;
