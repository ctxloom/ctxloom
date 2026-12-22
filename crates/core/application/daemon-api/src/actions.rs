//! The console's four actions as RPCs of the daemon (owner ruling
//! 2026-11-30): `SendMessage`, `CloseSession`, `StopSession` and
//! `AnswerApproval`. Each is the domain command the client used to send
//! through the coordinator, now sent by the daemon through its own core: the
//! client names resources, and the daemon owns the command's key, its
//! stream's root and the closed and not-hosted checks of a close and a stop.
//! No domain logic is added: a refusal is the domain's, typed, as the kernel
//! coded it, and a check made here is the one a client made before. Which
//! deliveries a target takes is its aggregate's decision, never made here.

use crate::answered::Accepted as _;
use std::sync::Arc;

use angzarr_embedded::v1::{event_page, CommandBook, Cover, DeliveryOutcome, Uuid};
use angzarr_embedded::Payload as _;
use approvals::ApprovalName;
use daemon_proto::v1;
use run_ports::Edge;
use sessions::{CloseSession, Delivery, SendMessage, SessionEvent, SessionName, SessionRef};

use crate::server::{invalid, Api};

use daemon_api_contract::{ApiError, ApiRefusal};

/// The cause a close from a session is recorded with.
const TOOL_CLOSE: &str = "closed by its owner";

/// The cause a close from the user is recorded with.
const USER_CLOSE: &str = "closed by the user";

/// Why a run is stopped by `session stop` (S19).
const STOP_REASON: &str = "stopped by the user";

/// The delivery `word` names; none (`wake`) is the gentlest.
fn delivery_of(word: &str) -> Option<Delivery> {
    match word {
        "" | "wake" => Some(Delivery::Wake),
        "steer" => Some(Delivery::Steer),
        "urgent" => Some(Delivery::Urgent),
        "interrupt" => Some(Delivery::Interrupt),
        _ => None,
    }
}

/// `id`, or one minted when the client named none.
fn id_or_minted(id: &str) -> String {
    match id {
        "" => uuid::Uuid::now_v7().to_string(),
        id => id.to_string(),
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The session `name` names, parsed.
    fn session_name(name: &str) -> Result<SessionName, ApiError> {
        SessionName::parse(name).map_err(|rejection| invalid(name, &rejection))
    }

    /// `requester`, the session sending a command, as the domain addresses
    /// it; none for the user (D25).
    async fn requester_of(&self, requester: &str) -> Result<Option<SessionRef>, ApiError> {
        if requester.is_empty() {
            return Ok(None);
        }
        let name = Self::session_name(requester)?;
        let project = self
            .get_project(v1::GetProjectRequest {
                name: name.project().to_string(),
            })
            .await?;
        Ok(Some(SessionRef {
            project_id: project.uid,
            session: name.uid(),
        }))
    }

    /// `command`, keyed `key`, sent to the stream of `target` through the
    /// daemon's own core: whether it was applied (not a duplicate).
    async fn command_session<M: angzarr_embedded::markup::DomainMessage>(
        &self,
        target: &SessionName,
        command: &M,
        key: &str,
    ) -> Result<bool, ApiError> {
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(target.root()),
            edition: None,
        };
        self.command(sessions::keyed_book(cover, command, key))
            .await
    }

    /// `book`, answered: applied unless the core had it already. The kill
    /// switch of a write applied and not yet answered (a test build's
    /// `test-die-after-apply`) is looked at once the core has it.
    async fn command(&self, book: CommandBook) -> Result<bool, ApiError> {
        Ok(self.command_answered(book).await?.0)
    }

    /// As [`Self::command`], with the events the core answered it with: the
    /// addressed stream's, or the duplicate's.
    async fn command_answered(
        &self,
        book: CommandBook,
    ) -> Result<(bool, Option<angzarr_embedded::v1::EventBook>), ApiError> {
        match self.parts.edge.handle(book).await {
            Ok(answered) => {
                self.dies_at("done");
                Ok((
                    answered.delivery() != DeliveryOutcome::Duplicate,
                    answered.events().cloned(),
                ))
            }
            Err(angzarr_embedded::Failure::Rejected(rejected)) => {
                Err(ApiRefusal::rejected(&rejected, crate::refusal_status::of(&rejected)).into())
            }
            Err(other) => Err(ApiError::failed(other)),
        }
    }

    /// `SendMessage`: the domain's `SendMessage` to `request.name`, keyed by
    /// the message's id (the client's, else minted), so the same id sent again
    /// is one message. The target's own aggregate decides on its recorded
    /// owner, engine and watches: nothing of the target is read first, and the
    /// answer is the event the command records.
    pub async fn send_message(
        &self,
        request: v1::SendMessageRequest,
    ) -> Result<v1::SendMessageResponse, ApiError> {
        let target = Self::session_name(&request.name)?;
        let delivery = delivery_of(&request.delivery).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.delivery.clone(),
                reason: "delivery".to_string(),
            }))
        })?;
        let message_id = id_or_minted(&request.request_id);
        let requester = self.requester_of(&request.requester).await?;
        // The turn the sender is in, read from the run's record: the client
        // names none, so no client can claim another's.
        let sender_turn = requester
            .as_ref()
            .and_then(|from| self.parts.board.board().turn_of(&from.session));
        let command = SendMessage {
            message_id: message_id.clone(),
            delivery,
            text: request.text,
            requester,
            in_reply_to: Some(request.in_reply_to).filter(|id| !id.is_empty()),
            record_unwakeable: false,
            sender_turn,
            notice_of: None,
        };
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(target.root()),
            edition: None,
        };
        let (applied, events) = self
            .command_answered(sessions::keyed_book(cover, &command, &message_id))
            .await?;
        // What the session recorded the message as: the kind asked, or the
        // nearest less urgent its engine honours.
        let delivered = recorded_delivery(events.as_ref(), &message_id);
        // A send that recorded no message (the session already held the id by
        // another route, or a notice of a turn it heard) is a DUPLICATE too.
        Ok(v1::SendMessageResponse {
            message_id,
            applied: Some(applied && delivered.is_some()),
            delivered,
        })
    }

    /// `CloseSession`: the domain's `CloseSession`, keyed by the session and
    /// its incarnation, so a second close is the first's duplicate and a
    /// close after a resume reopened it (which owes the next incarnation) is
    /// its own. A session closed already is told so, whoever closed it.
    pub async fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Result<v1::CloseSessionResponse, ApiError> {
        let target = Self::session_name(&request.name)?;
        let held = self
            .get_session(v1::GetSessionRequest {
                name: request.name.clone(),
                detail: false,
            })
            .await?;
        let cause = match request.requester.is_empty() {
            true => USER_CLOSE,
            false => TOOL_CLOSE,
        };
        let command = CloseSession {
            cause: cause.to_string(),
            requester: self.requester_of(&request.requester).await?,
            idle: None,
        };
        let applied = self
            .command_session(
                &target,
                &command,
                &format!("close:{}:{}", target.uid(), held.incarnation),
            )
            .await?;
        Ok(v1::CloseSessionResponse {
            session: Some(
                self.get_session(v1::GetSessionRequest {
                    name: request.name,
                    detail: false,
                })
                .await?,
            ),
            applied: Some(applied && !held.closed),
        })
    }

    /// `StopSession`: the session's current run asked to stop
    /// (`runs.RequestStop`), keyed by that run; the session stays open. A
    /// session with no owner is a terminal one, which the daemon hosts no
    /// run of: refused, its run ended or still its own process's.
    pub async fn stop_session(
        &self,
        request: v1::StopSessionRequest,
    ) -> Result<v1::StopSessionResponse, ApiError> {
        let target = Self::session_name(&request.name)?;
        let held = self
            .get_session(v1::GetSessionRequest {
                name: request.name.clone(),
                detail: false,
            })
            .await?;
        if held.owner.is_empty() {
            let harp = target.harp().to_string();
            return Err(match held.state == v1::session::State::Ended as i32 {
                true => ApiRefusal::of(&v1::SessionRunIsEnded { harp }),
                false => ApiRefusal::of(&v1::PrimaryIsNotHosted { harp }),
            }
            .into());
        }
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&target.uid(), held.incarnation)),
            edition: None,
        };
        let command = runs::RequestStop {
            reason: STOP_REASON.to_string(),
            requester: None,
            cause: "stopped".to_string(),
        };
        let key = format!("stop:{}:{}", target.uid(), held.incarnation);
        // A run that ended and is started again by nobody leaves no run to stop. One that a
        // next run follows is recorded as stopped, so the stop holds against that run.
        let nothing_to_stop = {
            let board = self.parts.board.board();
            board
                .run(&target.uid(), held.incarnation)
                .is_some_and(|run| {
                    run.state.ended.is_some()
                        && !started_again(&run.state, board.session(&target.uid()))
                })
        };
        let applied = match nothing_to_stop {
            true => false,
            false => {
                self.command(sessions::keyed_book(cover, &command, &key))
                    .await?
            }
        };
        Ok(v1::StopSessionResponse {
            session: Some(
                self.get_session(v1::GetSessionRequest {
                    name: request.name,
                    detail: false,
                })
                .await?,
            ),
            applied: Some(applied),
        })
    }

    /// The API, the streams holders keep open (`WatchRun` naming its holder)
    /// kept in `liveness` (the daemon's loop ends the run of a holder whose
    /// stream has been gone for its lease's time).
    pub fn tracking(self, liveness: Arc<daemon_application::Liveness>) -> Api<E> {
        Api {
            liveness: Some(liveness),
            ..self
        }
    }

    /// `AnswerApproval`: the runs domain's `AnswerRunAsk` to the run that
    /// holds the ask, keyed by the answer's id (the client's, else minted), so
    /// the same id sent again is one answer. A settled ask or an option it
    /// does not offer is the domain's refusal.
    pub async fn answer_approval(
        &self,
        request: v1::AnswerApprovalRequest,
    ) -> Result<v1::AnswerApprovalResponse, ApiError> {
        let ask = self
            .get_approval(v1::GetApprovalRequest {
                name: request.name.clone(),
            })
            .await?;
        let named = ApprovalName::parse(&request.name).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.name.clone(),
                reason: "shape".to_string(),
            }))
        })?;
        // Read back by the ask's own id, not the name it was asked by: a
        // listed `-2` is no one's once the ask settles, and renumbers.
        let read_back = if ask.uid.contains('/') {
            request.name.clone()
        } else {
            ApprovalName {
                project: named.project,
                ask: ask.uid.clone(),
            }
            .to_string()
        };
        let (run, request_id) = runs::parse_ask_uid(&ask.uid).ok_or_else(|| {
            ApiError::stream_id_invalid(sessions::IdInvalid {
                id: ask.uid.clone(),
            })
        })?;
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*run.as_bytes())),
            edition: None,
        };
        let command = runs::AnswerRunAsk {
            request_id: request_id.to_string(),
            option: request.option,
            message: request.message,
        };
        let key = format!("answer:{}", id_or_minted(&request.request_id));
        let applied = self
            .command(sessions::keyed_book(cover, &command, &key))
            .await?;
        Ok(v1::AnswerApprovalResponse {
            approval: Some(
                self.get_approval(v1::GetApprovalRequest { name: read_back })
                    .await?,
            ),
            applied: Some(applied),
        })
    }
}

/// The delivery word the `MessageSent` of `message_id` among `events` was
/// recorded under; none when the answer holds no such event.
fn recorded_delivery(
    events: Option<&angzarr_embedded::v1::EventBook>,
    message_id: &str,
) -> Option<String> {
    events?
        .pages
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => SessionEvent::from_any(any).ok(),
            _ => None,
        })
        .find_map(|event| match event {
            SessionEvent::MessageSent(sent) if sent.message_id == message_id => {
                Some(sessions::delivery_word(sent.delivery).to_string())
            }
            _ => None,
        })
}

/// Whether another run follows the ended `run` of `session` unasked: its host was lost, the daemon
/// handed it over or is restarting it, or mail waits (`session_policies`' re-host).
fn started_again(run: &runs::RunState, session: Option<&sessions::SessionState>) -> bool {
    let lost = matches!(
        run.ended,
        Some(
            runs::EndCause::RunnerLoss
                | runs::EndCause::LaunchOrphaned
                | runs::EndCause::Drained
                | runs::EndCause::DrainInterrupted
        )
    );
    lost || (run.stop_requested && runs::rehosts_after(&run.stop_cause))
        || session.is_some_and(|held| held.restart_owed.is_some() || !held.unhanded.is_empty())
}

#[cfg(test)]
#[path = "actions.test.rs"]
mod tests;
