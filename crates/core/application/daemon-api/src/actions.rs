//! The console's four actions as RPCs of the daemon (owner ruling
//! 2026-11-30): `SendMessage`, `CloseSession`, `StopSession` and
//! `AnswerApproval`. Each is the domain command the client used to send
//! through the coordinator, now sent by the daemon through its own core: the
//! client names resources, and the daemon owns the command's key, its
//! stream's root, which urgencies the target takes and the closed and
//! not-hosted checks. No domain logic is added: a refusal is the domain's,
//! typed, as the kernel coded it, and a check made here is the one a client
//! made before (`sessions_application::urgencies_of`).

use angzarr_embedded::v1::{CommandBook, Cover, DeliveryOutcome, Uuid};
use approvals::{AnswerApproval, ApprovalName, APPROVALS_DOMAIN};
use daemon_proto::v1;
use run_ports::Edge;
use sessions::{CloseSession, SendMessage, SessionName, SessionRef, Urgency};

use crate::server::{invalid, Api};
use daemon_api_contract::{ApiError, ApiRefusal};

/// The cause a close from a session is recorded with.
const TOOL_CLOSE: &str = "closed by its owner";

/// The cause a close from the user is recorded with.
const USER_CLOSE: &str = "closed by the user";

/// Why a run is stopped by `session stop` (S19).
const STOP_REASON: &str = "stopped by the user";

/// The urgency `word` names; none (`inform`) is the gentlest.
fn urgency_of(word: &str) -> Option<Urgency> {
    match word {
        "" | "inform" => Some(Urgency::Inform),
        "wake" => Some(Urgency::Wake),
        "steer" => Some(Urgency::Steer),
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
            domain: sessions::SESSION_DOMAIN.to_string(),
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
        match self.parts.edge.handle(book).await {
            Ok(answered) => {
                self.dies_at("done");
                Ok(answered.delivery != DeliveryOutcome::Duplicate)
            }
            Err(angzarr_embedded::Failure::Rejected(rejected)) => {
                Err(ApiRefusal::rejected(&rejected).into())
            }
            Err(other) => Err(ApiError::failed(other)),
        }
    }

    /// `SendMessage`: the domain's `SendMessage` to `request.name`, its
    /// evidence the target's as the daemon has it, keyed by the message's id
    /// (the client's, else minted), so the same id sent again is one
    /// message.
    pub async fn send_message(
        &self,
        request: v1::SendMessageRequest,
    ) -> Result<v1::SendMessageResponse, ApiError> {
        let target = Self::session_name(&request.name)?;
        let urgency = urgency_of(&request.urgency).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.urgency.clone(),
                reason: "urgency".to_string(),
            }))
        })?;
        let held = self
            .get_session(v1::GetSessionRequest {
                name: request.name.clone(),
            })
            .await?;
        if held.closed {
            return Err(sessions_refusal(&sessions::SessionIsClosed {
                harp: target.harp().to_string(),
            }));
        }
        // The terminal wake: a primary nobody watches takes an inform alone.
        if urgency == Urgency::Wake && held.owner.is_empty() && !held.wakeable {
            return Err(ApiRefusal::of(&v1::SessionIsInformOnly {
                harp: target.harp().to_string(),
            })
            .into());
        }
        let message_id = id_or_minted(&request.request_id);
        let command = SendMessage {
            message_id: message_id.clone(),
            urgency,
            text: request.text,
            requester: self.requester_of(&request.requester).await?,
            supported: sessions_application::urgencies_of(
                !held.owner.is_empty(),
                &held.engine,
                held.wakeable,
            ),
            in_reply_to: Some(request.in_reply_to).filter(|id| !id.is_empty()),
        };
        let applied = self.command_session(&target, &command, &message_id).await?;
        Ok(v1::SendMessageResponse {
            session: Some(
                self.get_session(v1::GetSessionRequest { name: request.name })
                    .await?,
            ),
            message_id,
            applied: Some(applied),
        })
    }

    /// `CloseSession`: the domain's `CloseSession`, keyed by the session, so
    /// a second close is the first's duplicate. A session closed already is
    /// told so, whoever closed it.
    pub async fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Result<v1::CloseSessionResponse, ApiError> {
        let target = Self::session_name(&request.name)?;
        let held = self
            .get_session(v1::GetSessionRequest {
                name: request.name.clone(),
            })
            .await?;
        let cause = match request.requester.is_empty() {
            true => USER_CLOSE,
            false => TOOL_CLOSE,
        };
        let command = CloseSession {
            cause: cause.to_string(),
            requester: self.requester_of(&request.requester).await?,
        };
        let applied = self
            .command_session(&target, &command, &format!("close:{}", target.uid()))
            .await?;
        Ok(v1::CloseSessionResponse {
            session: Some(
                self.get_session(v1::GetSessionRequest { name: request.name })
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
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&target.uid(), held.incarnation)),
            edition: None,
        };
        let command = runs::RequestStop {
            reason: STOP_REASON.to_string(),
        };
        let key = format!("stop:{}:{}", target.uid(), held.incarnation);
        let applied = self
            .command(sessions::keyed_book(cover, &command, &key))
            .await?;
        Ok(v1::StopSessionResponse {
            session: Some(
                self.get_session(v1::GetSessionRequest { name: request.name })
                    .await?,
            ),
            applied: Some(applied),
        })
    }

    /// `AnswerApproval`: the approvals domain's `AnswerApproval` to the ask's
    /// own stream, keyed by the answer's id (the client's, else minted), so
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
        let name = ApprovalName::parse(&request.name).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.name.clone(),
                reason: "shape".to_string(),
            }))
        })?;
        let root = uuid::Uuid::parse_str(&ask.uid).map_err(ApiError::failed)?;
        let cover = Cover {
            domain: APPROVALS_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let command = AnswerApproval {
            ask_id: name.ask,
            option: request.option,
            message: request.message,
        };
        let key = format!("answer:{}", id_or_minted(&request.request_id));
        let applied = self
            .command(sessions::keyed_book(cover, &command, &key))
            .await?;
        Ok(v1::AnswerApprovalResponse {
            approval: Some(
                self.get_approval(v1::GetApprovalRequest { name: request.name })
                    .await?,
            ),
            applied: Some(applied),
        })
    }
}

/// The sessions domain's refusal `refusal`, made here before any command is
/// sent, under the status its message declares.
fn sessions_refusal<T>(refusal: &T) -> ApiError
where
    T: sessions::Refusal + angzarr_embedded::markup::DomainMessage,
{
    ApiRefusal::typed(
        &angzarr_embedded::markup::TypedRefusal::of(refusal),
        <T as sessions::Refusal>::REFUSAL_STATUS,
    )
    .into()
}

#[cfg(test)]
#[path = "actions.test.rs"]
mod tests;
