//! `DeliverHookContext` (10c, the lean hook RPC): ONE call answers everything
//! a live session's hook carries, read from the PROJECTIONS with no round
//! awaited, except the record of what it hands.
//!
//! - The outbox-clear line, when this prompt's hook is the first to say it
//!   (RECORDED first, rule 6).
//! - Then what the session is owed, as `RedeliverContext` collects it, within
//!   what the clear line left.
//!
//! Both are joined by `setup_application::compose_context`, the one join
//! point of a hook's context. A hook carries NO message: a message reaches
//! its session through its run's feed (`TurnFed` recorded before the hand),
//! and one a run refused or never fed waits in the session's `unhanded` for
//! its next run.

use crate::answered::Accepted as _;
use angzarr_embedded::v1::{Cover, DeliveryOutcome, Uuid};
use daemon_proto::v1;
use run_ports::Edge;
use session_index::SessionRecord;
use sessions::SessionName;
use setup_application::{compose_context, outbox_clear_line, remaining};

use crate::reactions::budget_of;
use crate::server::Api;
use crate::{ApiError, ApiRefusal};

impl<E: Edge + 'static> Api<E> {
    /// `DeliverHookContext`: the outbox-clear line, then what the session is
    /// owed, joined within the hook's budget. A session the daemon does not know is refused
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
        let cleared = self.outbox_clear(&record, &request, budget).await?;
        // What the clear line left of the budget; none left, the owed context
        // waits (it stays owed).
        let used = setup_application::HOOK_CONTEXT_BUDGET - remaining(&[&cleared]);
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
            context: compose_context(&[&cleared, &owed.context]),
            changed: owed.changed,
            ..v1::HookContext::default()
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
}

#[cfg(test)]
#[path = "hook_context.test.rs"]
mod tests;
