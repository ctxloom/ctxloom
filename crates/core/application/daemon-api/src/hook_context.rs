//! `DeliverHookContext` (10c, the lean hook RPC): ONE call answers everything
//! a live session's hook carries, read from the PROJECTIONS with no round
//! awaited, except the record of what it hands.
//!
//! - A primary's pending messages of the deliveries the hook delivers (a
//!   prompt's: informs and wakes), as `setup_application::messages_context`
//!   fits them to the hook's budget, each in its own element with its id.
//!   They are RECORDED DELIVERED FIRST (`DeliverMessages`, keyed by session,
//!   context epoch, wake and ids: `sessions::hook_delivery_key`) and only
//!   then handed to the engine, through its feed
//!   (`agent_feed_port::AgentFeed::hand_context`, which takes the
//!   `Recorded` token only a non-DUPLICATE answer mints, rule 6): only the
//!   ids this call's record delivered are handed, so a retry, a hook whose
//!   print timed out, or a concurrent hook cannot offer them again in the
//!   same context. A message the budget cut off is not in the record and
//!   stays pending. The hook acknowledges nothing afterwards.
//! - Then what the session is owed, as `RedeliverContext` collects it,
//!   within what the messages left.
//!
//! Both are joined by `setup_application::compose_context`, the one join
//! point of a hook's context.

use crate::answered::Accepted as _;
use agent_feed_port::{Gate, Recorded};
use angzarr_embedded::v1::{event_page, Cover, DeliveryOutcome, Uuid};
use angzarr_embedded::{Failure, Payload};
use daemon_proto::v1;
use run_ports::Edge;
use session_index::SessionRecord;
use sessions::{DeliverMessages, SessionEvent, SessionName};
use setup_application::{
    compose_context, messages_context, outbox_clear_line, remaining, HookMessage,
};

use crate::reactions::budget_of;
use crate::server::Api;
use crate::{ApiError, ApiRefusal};

impl<E: Edge + 'static> Api<E> {
    /// `DeliverHookContext`: the messages the hook delivers (recorded
    /// delivered, then handed), then what the session is owed, joined within
    /// the hook's budget. A session the daemon does not know is refused
    /// `SessionNotFound`.
    pub async fn deliver_hook_context(
        &self,
        request: v1::DeliverHookContextRequest,
    ) -> Result<v1::HookContext, ApiError> {
        let name = SessionName::parse(&request.name).map_err(|_| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.name.clone(),
                reason: "shape".to_string(),
            }))
        })?;
        // No round awaited: the index as it stands.
        let record = self
            .parts
            .index
            .index()
            .find_by_id(&name.uid())
            .ok_or_else(|| {
                ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                    name: request.name.clone(),
                }))
            })?;
        let budget = budget_of(request.budget);
        let (messages, delivered) = self.hook_messages(&record, &request, budget).await?;
        let by_messages = setup_application::HOOK_CONTEXT_BUDGET - remaining(&[&messages]);
        let cleared = self
            .outbox_clear(&record, &request, budget.saturating_sub(by_messages))
            .await?;
        // What the messages and the clear line left of the budget; none
        // left, the owed context waits (it stays owed).
        let used = setup_application::HOOK_CONTEXT_BUDGET - remaining(&[&messages, &cleared]);
        let left = budget.saturating_sub(used);
        let owed = match left {
            0 => v1::RedeliveredContext::default(),
            left => {
                self.redeliver_context(v1::RedeliverContextRequest {
                    name: request.name.clone(),
                    carried_by: request.carried_by.clone(),
                    budget: u32::try_from(left).unwrap_or(u32::MAX),
                    caller: request.caller.clone(),
                })
                .await?
            }
        };
        Ok(v1::HookContext {
            context: compose_context(&[&messages, &cleared, &owed.context]),
            delivered: delivered.clone(),
            changed: owed.changed,
            offered: delivered,
        })
    }

    /// The line that `record`'s outbox is clear, when this prompt's hook is
    /// the first to hand it (Q-N6, rule 6): the fact `OutboxNoticeSaid` is
    /// RECORDED, keyed by the clear it says, BEFORE the line is returned, and
    /// a DUPLICATE answer (another hook, or a projection that has not yet
    /// folded it) hands nothing. Only a hook that delivers messages (a
    /// prompt's) says it, and only when `room` characters hold the line; it
    /// never wakes the agent.
    pub(crate) async fn outbox_clear(
        &self,
        record: &SessionRecord,
        request: &v1::DeliverHookContextRequest,
        room: usize,
    ) -> Result<String, ApiError> {
        let Some(outbox) = record.outbox.as_ref().filter(|outbox| {
            outbox.phase == sessions::OutboxPhase::Clear
                && !outbox.flushed_key.is_empty()
                && outbox.said_key != outbox.flushed_key
        }) else {
            return Ok(String::new());
        };
        if request.deliveries.is_empty() {
            return Ok(String::new());
        }
        let line = outbox_clear_line(outbox.delivered, outbox.duplicate, outbox.set_aside);
        if line.chars().count() > room {
            return Ok(String::new());
        }
        // RECORD, then hand: a hook that dies between the two loses the line,
        // and nothing, replayed or restarted, says it twice.
        match self.outbox_said(record, &outbox.flushed_key).await? {
            true => Ok(line),
            false => Ok(String::new()),
        }
    }

    /// `OutboxNoticeSaid` recorded on `record`'s session, keyed by the clear
    /// it says: whether this was the first time (a DUPLICATE was said).
    async fn outbox_said(
        &self,
        record: &SessionRecord,
        flushed_key: &str,
    ) -> Result<bool, ApiError> {
        let root = uuid::Uuid::parse_str(&record.id).map_err(|_| ApiError::Failed {
            detail: format!("the session id {} is not a UUID", record.id),
        })?;
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let fact = sessions::RecordOutboxNoticeSaid {
            flushed_key: flushed_key.to_string(),
        };
        let key = sessions::outbox_said_key(&record.id, flushed_key);
        let answered = self
            .parts
            .edge
            .record(sessions::fact_book(cover, &fact, &key))
            .await
            .map_err(ApiError::failed)?;
        Ok(answered.delivery() != DeliveryOutcome::Duplicate)
    }

    /// The messages of `request.deliveries` pending for the primary `record`,
    /// within `budget`: RECORDED delivered, then their context and the ids it
    /// carries. A child's messages are its turns, so it is given none here.
    /// Nothing is recorded, or handed, when the session's engine cannot carry
    /// a context at this hook (the messages stay pending), when nothing is
    /// offered and no wake line is to be redeemed, or when the record is a
    /// DUPLICATE.
    async fn hook_messages(
        &self,
        record: &SessionRecord,
        request: &v1::DeliverHookContextRequest,
        budget: usize,
    ) -> Result<(String, Vec<String>), ApiError> {
        let none = || Ok((String::new(), Vec::new()));
        if record.owner.is_some() {
            return none();
        }
        // The pending messages are copied out before the index is locked for
        // the senders' names: one projection's lock at a time.
        let owed = crate::watch::released(&self.parts.pending, &self.parts.board, &record.id);
        let pending: Vec<HookMessage> = {
            let index = self.parts.index.index();
            owed.into_iter()
                .map(|message| HookMessage {
                    sender: hook_sender(
                        message.sender.map(|sender| index.name_of_ref(&sender)),
                        &message.message_id,
                    ),
                    id: message.message_id,
                    delivery: sessions::delivery_word(message.delivery).to_string(),
                    text: message.text,
                    in_reply_to: message.in_reply_to,
                })
                .collect()
        };
        let deliveries: Vec<&str> = request.deliveries.iter().map(String::as_str).collect();
        let offered = messages_context(&pending, &deliveries, &record.harp, budget);
        // A stale wake (nothing waits) is still redeemed by this call.
        if offered.ids.is_empty() && request.wake_nonce.is_empty() {
            return none();
        }
        // Rule 6: only the engine's feed hands text into its LLM, behind the
        // token of a recorded delivery. An engine that cannot carry a context
        // here is handed nothing and nothing is recorded: what waits stays
        // pending.
        let Some(engine) = self
            .deliveries
            .as_ref()
            .and_then(|deliveries| deliveries.engine(&record.engine))
        else {
            return none();
        };
        let feed = engine.feed();
        if !feed.carries_context(&request.carried_by) {
            return none();
        }
        // RECORD, then hand.
        //
        // ACCEPTED DIVERGENCE (owner ruling 2026-12-10: "note that this is a
        // divergence and breaks angzarr guarantees, but we're going to
        // tolerate it -- record it delivered and then feed it to the agent"):
        // the store says "delivered" BEFORE the agent has the message. A hook
        // that dies, times out or fails to print after this record leaves a
        // recorded "delivered" for a message the agent never saw, and nothing
        // here offers it again in this context. That supersedes the
        // 2026-11-19 at-least-once ruling for hook-context delivery; the
        // message stays visible through `session show`, and a new context
        // epoch (a clear, a finished compaction) is a new delivery under a
        // new key. Do not move the record after the hand, and do not add an
        // acknowledgement back: a hook's ack shares its deadline with the
        // hold's flush, and a timed-out ack recorded nothing, so the same
        // message was offered on every prompt.
        let Some((recorded, delivered)) = self
            .messages_handed(record, &offered.ids, &request.wake_nonce)
            .await?
        else {
            return none();
        };
        // What another delivery took first (its record delivered fewer of
        // the ids than were read pending) is not handed here.
        let context = match delivered == offered.ids {
            true => offered.context,
            false => {
                let kept: Vec<HookMessage> = pending
                    .into_iter()
                    .filter(|message| delivered.contains(&message.id))
                    .collect();
                messages_context(&kept, &deliveries, &record.harp, budget).context
            }
        };
        if context.is_empty() {
            return Ok((String::new(), delivered));
        }
        let text = feed
            .hand_context(recorded, &request.carried_by, &context)
            .unwrap_or_default();
        Ok((text, delivered))
    }

    /// `ids` (and the wake `nonce` its prompt was) recorded delivered on
    /// `record`'s session, keyed by its context epoch
    /// (`sessions::hook_delivery_key`): the right to hand them, and the ids
    /// the aggregate recorded (those still pending at the record). None for a
    /// DUPLICATE, which another call recorded first.
    async fn messages_handed(
        &self,
        record: &SessionRecord,
        ids: &[String],
        nonce: &str,
    ) -> Result<Option<(Recorded, Vec<String>)>, ApiError> {
        let root = uuid::Uuid::parse_str(&record.id).map_err(|_| ApiError::Failed {
            detail: format!("the session id {} is not a UUID", record.id),
        })?;
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let command = DeliverMessages {
            message_ids: ids.to_vec(),
            wake_nonce: nonce.to_string(),
        };
        let key = sessions::hook_delivery_key(&record.id, record.context_epoch, nonce, ids);
        let answered = match self
            .parts
            .edge
            .handle(sessions::keyed_book(cover, &command, &key))
            .await
        {
            Ok(answered) => answered,
            Err(Failure::Rejected(rejected)) => {
                return Err(
                    ApiRefusal::rejected(&rejected, crate::refusal_status::of(&rejected)).into(),
                )
            }
            Err(other) => return Err(ApiError::failed(other)),
        };
        let delivered = delivered_ids(answered.events());
        Ok(
            Recorded::answered(Gate::MessagesDelivered, answered.delivery())
                .map(|recorded| (recorded, delivered)),
        )
    }

    /// `AcknowledgeHookDelivery`: LEGACY. A hook of an earlier build printed
    /// and flushed what `DeliverHookContext` offered and sends this to record
    /// it; `DeliverHookContext` now records what it hands itself, so a
    /// current hook sends nothing. Kept so a hook of an earlier build in the
    /// field is answered: `message_ids` are recorded delivered and the wake
    /// `wake_nonce` redeemed. Idempotent: an id already delivered, or a
    /// repeat of this very call, records nothing and answers none.
    pub async fn acknowledge_hook_delivery(
        &self,
        request: v1::AcknowledgeHookDeliveryRequest,
    ) -> Result<v1::HookDeliveryAcknowledged, ApiError> {
        let name = SessionName::parse(&request.name).map_err(|_| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.name.clone(),
                reason: "shape".to_string(),
            }))
        })?;
        let record = self
            .parts
            .index
            .index()
            .find_by_id(&name.uid())
            .ok_or_else(|| {
                ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                    name: request.name.clone(),
                }))
            })?;
        let delivered = self
            .record_delivery(&record, &request.message_ids, &request.wake_nonce)
            .await?;
        Ok(v1::HookDeliveryAcknowledged { delivered })
    }

    /// `ids` and the wake `nonce` recorded delivered on `record`'s session
    /// (the hook's ack, after it printed them), keyed `deliver:<session>:<nonce>:<ids, comma-joined>` (as the
    /// caller's `deliver`): the ids the aggregate recorded (those still
    /// pending; none for a DUPLICATE, which another call recorded).
    async fn record_delivery(
        &self,
        record: &SessionRecord,
        ids: &[String],
        nonce: &str,
    ) -> Result<Vec<String>, ApiError> {
        let root = uuid::Uuid::parse_str(&record.id).map_err(|_| ApiError::Failed {
            detail: format!("the session id {} is not a UUID", record.id),
        })?;
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let command = DeliverMessages {
            message_ids: ids.to_vec(),
            wake_nonce: nonce.to_string(),
        };
        let key = format!("deliver:{}:{nonce}:{}", record.id, ids.join(","));
        let answered = match self
            .parts
            .edge
            .handle(sessions::keyed_book(cover, &command, &key))
            .await
        {
            Ok(answered) => answered,
            Err(Failure::Rejected(rejected)) => {
                return Err(
                    ApiRefusal::rejected(&rejected, crate::refusal_status::of(&rejected)).into(),
                )
            }
            Err(other) => return Err(ApiError::failed(other)),
        };
        if answered.delivery() == DeliveryOutcome::Duplicate {
            return Ok(Vec::new());
        }
        Ok(delivered_ids(answered.events()))
    }
}

/// Who a message is from, as its element says (`HookMessage::sender`): the
/// session that sent it, by name; with no requester, the daemon's own
/// notices (told by their id, `session_policies::is_daemon_message`) are
/// `ctxloom`, and the rest (empty) the user's. Nothing but a message the
/// user sent is ever from the user. DRAFT (2026-11-19).
fn hook_sender(requester: Option<String>, id: &str) -> String {
    match requester {
        Some(name) => name,
        None if session_policies::is_daemon_message(id) => {
            setup_application::DAEMON_SENDER.to_string()
        }
        None => String::new(),
    }
}

/// The ids every `MessagesDelivered` among `events` names, in order.
fn delivered_ids(events: Option<&angzarr_embedded::v1::EventBook>) -> Vec<String> {
    events
        .into_iter()
        .flat_map(|book| book.pages.iter())
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => SessionEvent::from_any(any).ok(),
            _ => None,
        })
        .filter_map(|event| match event {
            SessionEvent::MessagesDelivered(delivered) => Some(delivered.message_ids),
            _ => None,
        })
        .flatten()
        .collect()
}

#[cfg(test)]
#[path = "hook_context.test.rs"]
mod tests;
