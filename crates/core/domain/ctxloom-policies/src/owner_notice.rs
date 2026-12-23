//! The owner-notice policies: a child's run ended, a turn it was given
//! messages for ended, or the session gave up re-hosting it, so its owner is
//! sent a wake saying so.
//!
//! The message id is the key, and it is derived from the event alone:
//! `notice:<child>:<incarnation>` for a run's end and
//! `notice:<child>:<run>:<turn>` for a turn's. The session dedupes a repeated
//! message id, so a replay, a catch-up or a resend of the event records no
//! second `MessageSent`: the owner's LLM is told once (rule 6), the
//! session's `MessageSent` being the keyed fact recorded first.

use std::time::Duration;

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::{
    FeedGaveUp, InterruptObserved, RunEvent, TurnConcluded,
    TurnConcludedInterrupted as Interrupted, TurnConcludedOutcome as Outcome,
};
use sessions::{
    parse_id, ChildTurn, Delivery, IncarnationEnded, RehostGivenUp, SendMessage, SessionRef,
    SessionRoot,
};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, MergedInterruptNoticePolicy, MergedInterruptNoticePolicyCommand,
    MergedInterruptNoticePolicyRefusal, MergedInterruptNoticePolicyRefusalSends,
    MergedInterruptNoticePolicySends, OwnerNoticePolicy, OwnerNoticePolicyCommand,
    OwnerNoticePolicyRefusal, OwnerNoticePolicyRefusalSends, OwnerNoticePolicySends,
    OwnerTurnNoticePolicy, OwnerTurnNoticePolicyCommand, OwnerTurnNoticePolicyRefusal,
    OwnerTurnNoticePolicyRefusalSends, OwnerTurnNoticePolicySends, PolicyContext,
    RehostGivenUpNoticePolicy, RehostGivenUpNoticePolicyCommand, RehostGivenUpNoticePolicyRefusal,
    RehostGivenUpNoticePolicyRefusalSends, RehostGivenUpNoticePolicySends,
    UndeliverableNoticePolicy, UndeliverableNoticePolicyCommand, UndeliverableNoticePolicyRefusal,
    UndeliverableNoticePolicyRefusalSends, UndeliverableNoticePolicySends,
};

/// The start of the id of a notice the policy sends.
const NOTICE_PREFIX: &str = "notice:";

/// The cause an interrupted `TurnConcluded` records for an interrupt message (the others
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
        // An owner closed or purged before its child's run ended is told
        // nothing: such a session takes no message, and no one is owed the news.
        if let OwnerNoticePolicyRefusal::SessionIsClosed(_)
        | OwnerNoticePolicyRefusal::NoSession(_) = refusal
        {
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
    let how = match sessions::killed_by(&ended.cause) {
        Some(signal) => format!(
            "its engine was killed by signal {}",
            runs::signal_text(signal)
        ),
        None => ended.cause.clone(),
    };
    let text = format!(
        "child {} ended its run {}: {how}{why}",
        ended.harp, ended.incarnation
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

/// `RehostGivenUp` on a child → `SendMessage` to its owner.
#[derive(Clone, Debug, Default)]
pub struct RehostGivenUpNotice;

impl RehostGivenUpNoticePolicy for RehostGivenUpNotice {
    fn rehost_given_up(
        &self,
        given_up: &RehostGivenUp,
        ctx: &PolicyContext,
    ) -> Result<Outputs<RehostGivenUpNoticePolicySends>, Bug> {
        let child = ctx.source_root().to_string();
        Ok(match rehost_notice(&child, given_up) {
            Some((owner, message)) => Outputs::new().send_to(SessionRoot::of(owner), message),
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        _command: RehostGivenUpNoticePolicyCommand,
        refusal: RehostGivenUpNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<RehostGivenUpNoticePolicyRefusalSends>, Bug> {
        // An owner closed before its child was given up is told nothing, as a
        // child's end is not.
        if let RehostGivenUpNoticePolicyRefusal::SessionIsClosed(_)
        | RehostGivenUpNoticePolicyRefusal::NoSession(_) = refusal
        {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            RehostGivenUpNoticePolicyRefusal::NoSession(_) => "NoSession",
            RehostGivenUpNoticePolicyRefusal::SessionIsClosed(_) => "SessionIsClosed",
            RehostGivenUpNoticePolicyRefusal::NotOwner(_) => "NotOwner",
            RehostGivenUpNoticePolicyRefusal::DeliveryUnsupported(_) => "DeliveryUnsupported",
            RehostGivenUpNoticePolicyRefusal::SessionNotWakeable(_) => "SessionNotWakeable",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SendMessage")
            .arg("refusal", refusal))
    }
}

/// The owner's stream and the notice it is owed for `child`, left ended at
/// the incarnation `given_up` names; none for a child with no owner. Keyed by
/// the child and that incarnation, so a replay is the session's duplicate.
fn rehost_notice(child: &str, given_up: &RehostGivenUp) -> Option<(Uuid, SendMessage)> {
    let owner: &SessionRef = given_up.owner.as_ref()?;
    // The words a model reads, approved by the owner. The two causes keep their own keys and
    // words: the hourly budget counts restarts, the time limit names how long it kept failing.
    let (reason, text) = match given_up.streak_seconds {
        None => (
            "rehost-budget",
            format!(
                "child {} ended and will not be started again by itself: it was restarted {} \
                 times in the last hour, its limit {}. Send it a message to try again.",
                given_up.harp, given_up.recent, given_up.limit
            ),
        ),
        Some(seconds) => (
            "retry-time-limit",
            format!(
                "child {} ended and will not be started again by itself: it kept failing for \
                 {}. Send it a message to try again.",
                given_up.harp,
                duration_text::format_exact(Duration::from_secs(seconds))
            ),
        ),
    };
    let key = format!("{NOTICE_PREFIX}{child}:{}:{reason}", given_up.incarnation);
    addressed(&owner.session, key, text, None)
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
    fn turn_concluded(
        &self,
        event: &TurnConcluded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwnerTurnNoticePolicySends>, Bug> {
        Self::told(ctx, RunEvent::TurnConcluded(event.clone()))
    }

    fn refused(
        &self,
        _command: OwnerTurnNoticePolicyCommand,
        refusal: OwnerTurnNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<OwnerTurnNoticePolicyRefusalSends>, Bug> {
        // An owner closed or purged before its child's run ended is told
        // nothing: such a session takes no message, and no one is owed the news.
        if let OwnerTurnNoticePolicyRefusal::SessionIsClosed(_)
        | OwnerTurnNoticePolicyRefusal::NoSession(_) = refusal
        {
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

/// An `InterruptObserved` on a run → `SendMessage` to the session that sent an interrupt the
/// engine merged into a pending one.
#[derive(Clone, Debug, Default)]
pub struct MergedInterruptNotice;

impl MergedInterruptNoticePolicy for MergedInterruptNotice {
    fn interrupt_observed(
        &self,
        event: &InterruptObserved,
        ctx: &PolicyContext,
    ) -> Result<Outputs<MergedInterruptNoticePolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        Ok(
            match merged_notice(&run, &RunEvent::InterruptObserved(event.clone())) {
                Some((sender, message)) => Outputs::new().send_to(SessionRoot::of(sender), message),
                None => Outputs::new(),
            },
        )
    }

    fn refused(
        &self,
        _command: MergedInterruptNoticePolicyCommand,
        refusal: MergedInterruptNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<MergedInterruptNoticePolicyRefusalSends>, Bug> {
        // A sender closed before the news is told nothing: a closed session takes no message.
        if let MergedInterruptNoticePolicyRefusal::SessionIsClosed(_)
        | MergedInterruptNoticePolicyRefusal::NoSession(_) = refusal
        {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            MergedInterruptNoticePolicyRefusal::NoSession(_) => "NoSession",
            MergedInterruptNoticePolicyRefusal::SessionIsClosed(_) => "SessionIsClosed",
            MergedInterruptNoticePolicyRefusal::NotOwner(_) => "NotOwner",
            MergedInterruptNoticePolicyRefusal::DeliveryUnsupported(_) => "DeliveryUnsupported",
            MergedInterruptNoticePolicyRefusal::SessionNotWakeable(_) => "SessionNotWakeable",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SendMessage")
            .arg("refusal", refusal))
    }
}

/// A `FeedGaveUp` on a run → `SendMessage` to each session that sent a message the feed gave up
/// on: the message is undeliverable, and its sender is told so, once.
#[derive(Clone, Debug, Default)]
pub struct UndeliverableNotice;

impl UndeliverableNoticePolicy for UndeliverableNotice {
    fn feed_gave_up(
        &self,
        gave: &FeedGaveUp,
        ctx: &PolicyContext,
    ) -> Result<Outputs<UndeliverableNoticePolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        Ok(undeliverable_notices(&run, gave)
            .into_iter()
            .fold(Outputs::new(), |outputs, (sender, message)| {
                outputs.send_to(SessionRoot::of(sender), message)
            }))
    }

    fn refused(
        &self,
        _command: UndeliverableNoticePolicyCommand,
        refusal: UndeliverableNoticePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<UndeliverableNoticePolicyRefusalSends>, Bug> {
        // A sender closed before the news is told nothing: a closed session takes no message.
        if let UndeliverableNoticePolicyRefusal::SessionIsClosed(_)
        | UndeliverableNoticePolicyRefusal::NoSession(_) = refusal
        {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            UndeliverableNoticePolicyRefusal::NoSession(_) => "NoSession",
            UndeliverableNoticePolicyRefusal::SessionIsClosed(_) => "SessionIsClosed",
            UndeliverableNoticePolicyRefusal::NotOwner(_) => "NotOwner",
            UndeliverableNoticePolicyRefusal::DeliveryUnsupported(_) => "DeliveryUnsupported",
            UndeliverableNoticePolicyRefusal::SessionNotWakeable(_) => "SessionNotWakeable",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SendMessage")
            .arg("refusal", refusal))
    }
}

/// The notice each sender is owed for the messages `gave` of run `run` gave up on, one per message
/// whose sender is a session (the user has none to tell). Keyed by the run and the message, so a
/// replay tells the sender once.
fn undeliverable_notices(run: &str, gave: &FeedGaveUp) -> Vec<(Uuid, SendMessage)> {
    gave.messages
        .iter()
        .filter_map(|owed| {
            let id = &owed.message_id;
            addressed(
                &owed.requester.as_ref()?.session,
                format!("{NOTICE_PREFIX}undeliverable:{run}:{id}"),
                format!(
                    "your message {id} is undeliverable: the engine refused it repeatedly, so it was given up and will not be delivered"
                ),
                None,
            )
        })
        .collect()
}

/// The sender's stream and the notice it is owed for an interrupt `event` observed on run `run`;
/// none when the interrupt asked its own cut, when the user sent it (no session to tell), or when
/// the event is no interrupt's observation. Keyed by the run and the message, so a replay tells
/// the sender once.
fn merged_notice(run: &str, event: &RunEvent) -> Option<(Uuid, SendMessage)> {
    let RunEvent::InterruptObserved(observed) = event else {
        return None;
    };
    if !observed.merged {
        return None;
    }
    let id = observed.message_ids.first()?;
    addressed(
        &observed.requester.as_ref()?.session,
        format!("{NOTICE_PREFIX}merged:{run}:{id}"),
        format!(
            "your interrupt {id} was merged into the interrupt already pending on the turn in flight"
        ),
        None,
    )
}

/// The owner's stream and the notice it is owed for the turn `event` concluded on
/// run `run`; none when the turn tells the owner nothing: no owner, no message
/// it was given, a turn cut by the run's stop (told as the run's end), the
/// owner's own interrupt, or an event that is no turn's end.
fn turn_notice(run: &str, event: &RunEvent) -> Option<(Uuid, SendMessage)> {
    let RunEvent::TurnConcluded(done) = event else {
        return None;
    };
    if done.message_ids.is_empty() {
        return None;
    }
    let owner = done.owner.as_ref()?;
    let text = match &done.outcome {
        Outcome::Completed(_) => format!(
            "child {} finished its turn for {}",
            done.harp,
            done.message_ids.join(", ")
        ),
        // A turn the run's host was lost under failed as far as its owner is concerned.
        Outcome::Failed(_) | Outcome::Lost(_) => format!(
            "child {} failed its turn for {}",
            done.harp,
            done.message_ids.join(", ")
        ),
        Outcome::Interrupted(cut) => interrupted_line(owner, &done.harp, cut)?,
    };
    addressed(
        &owner.session,
        turn_key(&done.session, run, done.turn),
        text,
        Some(of_turn(&done.session, done.incarnation, done.turn)),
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
fn interrupted_line(owner: &runs::Requester, harp: &str, cut: &Interrupted) -> Option<String> {
    if cut.cause != INTERRUPTED || cut.requester.as_ref() == Some(owner) {
        return None;
    }
    let who = cut
        .requester
        .as_ref()
        .map_or("the user", |by| by.session.as_str());
    Some(format!("child {harp}'s turn was interrupted by {who}"))
}

#[cfg(test)]
#[path = "owner_notice.test.rs"]
mod tests;
