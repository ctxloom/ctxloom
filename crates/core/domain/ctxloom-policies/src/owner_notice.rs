//! The owner-notice policy: a child's run ended, so its owner is sent a wake
//! saying so.
//!
//! The message id is the key, `notice:<child>:<incarnation>`, and it is
//! derived from the `IncarnationEnded` alone. The session dedupes a repeated
//! message id, so a replay, a catch-up or a resend of the event records no
//! second `MessageSent`: the owner's LLM is told once (rule 6), the
//! session's `MessageSent` being the keyed fact recorded first.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use sessions::{
    parse_id, runner_hosts, Delivery, IncarnationEnded, SendMessage, SessionAggregate,
    SessionEvent, SessionRef,
};

/// The start of the id of a notice the policy sends.
const NOTICE_PREFIX: &str = "notice:";

/// Ends no owner is told of: the run's host was lost or the daemon ended it
/// to hand it over or restart it, and a re-host continues the child.
const SILENT_CAUSES: [&str; 3] = ["orphaned", "drained", "restarted"];

/// `IncarnationEnded` on a child → `SendMessage` to its owner.
pub(crate) struct OwnerNotice;

impl Policy for OwnerNotice {
    const NAME: &'static str = "ctxloom-policies::owner_notice";
    type Source = SessionAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let SessionEvent::IncarnationEnded(ended) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let child = ctx.source_root().to_string();
        Ok(notice(&child, &ended).map(|(owner, message)| Commands::none().to(owner, message)))
    }
}

/// The owner's stream and the notice it is owed for `child`'s `ended`
/// incarnation; none when the end is not to be told: no owner (a top-level
/// session), `notice_parent` false, or a silent cause.
fn notice(child: &str, ended: &IncarnationEnded) -> Option<(Uuid, SendMessage)> {
    let owner: &SessionRef = ended.owner.as_ref()?;
    // A child no runner hosts is told by the daemon loop.
    if !ended.notice_parent
        || SILENT_CAUSES.contains(&ended.cause.as_str())
        || !runner_hosts(&ended.engine)
    {
        return None;
    }
    let root = Uuid::from_bytes(*parse_id(&owner.session).ok()?.as_bytes());
    let key = format!("{NOTICE_PREFIX}{child}:{}", ended.incarnation);
    Some((
        root,
        SendMessage {
            message_id: key,
            delivery: Delivery::Wake,
            text: format!(
                "child {} ended its run {}: {}",
                ended.harp, ended.incarnation, ended.cause
            ),
            requester: None,
            in_reply_to: None,
            record_unwakeable: true,
        },
    ))
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(OwnerNotice)
        .expect("the owner-notice policy registers once");
}

#[cfg(test)]
#[path = "owner_notice.test.rs"]
mod tests;
