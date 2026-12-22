//! The client's half of the permission asks (step 8 U4): the user's listing
//! and answer (`AnswerApproval` through the coordinator's `HandleSync` on
//! projector `pending-approvals`), and the MCP server's ask, wait and
//! withdrawal, as a [`Caller`] sends them; the daemon's half is
//! `daemon-api`'s `approvals`.

use angzarr_embedded::v1::Cover;
use approvals::ApprovalName;
use daemon_api_contract::{ApiRejection, Rejection};
use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;
use runs::{fact_book, parse_ask_uid, RecordRunAskWithdrawn, RunRejection, RUN_DOMAIN};

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// How an ask was settled, when `error` is an answer refused for a settled
/// ask. The refusal reaches the client without its fields, so the client
/// says the ask from the approval it answered.
pub fn settled_of(error: &CallError) -> Option<String> {
    match error {
        CallError::Refused(Rejection::Runs(RunRejection::AskSettled { how, .. })) => {
            Some(how.clone())
        }
        _ => None,
    }
}

/// The name that always names `approval`: its project and its full request id (its `uid`),
/// which no other ask shares, where its listed name (`ask-tidy-wren`) may be widened or
/// reused as asks come and go.
pub fn full_name(approval: &v1::Approval) -> String {
    match ApprovalName::parse(&approval.name) {
        Some(name) if !approval.uid.is_empty() && !approval.uid.contains('/') => ApprovalName {
            project: name.project,
            ask: approval.uid.clone(),
        }
        .to_string(),
        _ => approval.name.clone(),
    }
}

/// The ask an approval's name ends with.
pub fn ask_of(approval: &v1::Approval) -> &str {
    approval.name.rsplit('/').next().unwrap_or_default()
}

/// The ask an answer is for: named by its own id, or by the session that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerTarget {
    /// An ask's name (`ask-...`), or its full resource name, of any project.
    Ask(String),
    /// The harp of the asking session, while exactly one of its asks waits.
    Session(String),
}

/// What an answer came to: the ask as the daemon has it after, and whether
/// this call applied it.
#[derive(Clone, Debug, PartialEq)]
pub struct Answered {
    pub approval: v1::Approval,
    pub applied: bool,
}

/// The user's approvals verbs (`session asks`, `session answer`), as the CLI calls them.
#[allow(async_fn_in_trait)]
pub trait ApprovalAnswers {
    /// This project's waiting asks; under the root `root` (a harp) only,
    /// when it names one.
    async fn list_approvals(
        &self,
        root: Option<&str>,
    ) -> Result<v1::ListApprovalsResponse, CallError>;

    /// The waiting ask `target` names.
    async fn approval(&self, target: &AnswerTarget) -> Result<v1::Approval, CallError>;

    /// `approval` answered with `option` and `message`.
    async fn answer(
        &self,
        approval: &v1::Approval,
        option: &str,
        message: &str,
    ) -> Result<Answered, CallError>;
}

impl<D: Daemons> Caller<D> {
    async fn got(&self, api: &D::Api, ask: &str) -> Result<v1::Approval, Called> {
        api.get_approval(v1::GetApprovalRequest {
            name: ApprovalName {
                project: self.project.harp().to_string(),
                ask: ask.to_string(),
            }
            .to_string(),
        })
        .await
    }

    /// The ask named `name`, a full resource name, in whatever project it
    /// belongs to.
    async fn got_named(&self, api: &D::Api, name: &str) -> Result<v1::Approval, Called> {
        api.get_approval(v1::GetApprovalRequest {
            name: name.to_string(),
        })
        .await
    }

    /// `session asks [--session <harp>]`: this project's waiting asks, under the
    /// root session `root` names when it names one.
    pub async fn list_approvals(
        &self,
        root: Option<&str>,
    ) -> Result<v1::ListApprovalsResponse, CallError> {
        if self.is_anywhere() {
            return Err(CallError::Refused(Rejection::Api(
                ApiRejection::ProjectUnknown {
                    cwd: self.context.cwd.clone(),
                },
            )));
        }
        let root = match root {
            Some(root) => self.target(root)?.to_string(),
            None => String::new(),
        };
        let request = v1::ListApprovalsRequest {
            parent: self.project.to_string(),
            root,
            waiting: true,
            ..v1::ListApprovalsRequest::default()
        };
        on_daemon!(self, |api| api.list_approvals(request.clone()).await)
    }

    /// The ask `target` names: an ask's own name (`ask-...`) or full resource name
    /// (`projects/{p}/approvals/{ask}`, of any project), or the session that asked, by its harp,
    /// while exactly one of its asks waits. The kind is the caller's; the text is never read to
    /// tell them apart.
    pub async fn approval(&self, target: &AnswerTarget) -> Result<v1::Approval, CallError> {
        match target {
            AnswerTarget::Ask(word) => self.ask_named(word).await,
            AnswerTarget::Session(harp) => self.ask_of_session(harp).await,
        }
    }

    async fn ask_named(&self, word: &str) -> Result<v1::Approval, CallError> {
        if let Some(name) = ApprovalName::parse(word) {
            let name = name.to_string();
            return on_daemon!(self, |api| self.got_named(api, &name).await);
        }
        if self.is_anywhere() {
            return Err(CallError::Refused(Rejection::Api(
                ApiRejection::ApprovalNeedsProject {
                    word: word.to_string(),
                },
            )));
        }
        on_daemon!(self, |api| self.got(api, word).await)
    }

    async fn ask_of_session(&self, word: &str) -> Result<v1::Approval, CallError> {
        if self.is_anywhere() {
            return Err(CallError::Refused(Rejection::Api(
                ApiRejection::ApprovalNeedsProject {
                    word: word.to_string(),
                },
            )));
        }
        let child = self.target(word)?.to_string();
        let listed = self.list_approvals(None).await?;
        let mut waiting: Vec<v1::Approval> = listed
            .approvals
            .into_iter()
            .filter(|approval| approval.child == child)
            .collect();
        match waiting.len() {
            0 => Err(CallError::Refused(Rejection::Api(
                ApiRejection::ApprovalNoneWaiting {
                    harp: word.to_string(),
                },
            ))),
            1 => Ok(waiting.remove(0)),
            _ => Err(CallError::Refused(Rejection::Api(
                ApiRejection::ApprovalAmbiguous {
                    harp: word.to_string(),
                    asks: waiting.iter().map(|a| ask_of(a).to_string()).collect(),
                },
            ))),
        }
    }

    /// `session answer`: `approval` answered with `option` (and
    /// `message`, a claude deny's). The daemon keys it by an id minted once
    /// per call, the same on the retry on a new daemon, so the retry is one
    /// answer; a settled ask, or an option it does not offer, is refused by
    /// the approvals domain, typed.
    pub async fn answer_approval(
        &self,
        approval: &v1::Approval,
        option: &str,
        message: &str,
    ) -> Result<Answered, CallError> {
        let request = v1::AnswerApprovalRequest {
            // The ask's full id, not its listed name: `-2` renumbers as asks
            // settle, and the plain name may come to be another ask's.
            name: full_name(approval),
            option: option.to_string(),
            message: message.to_string(),
            request_id: (self.ids)(),
            caller: Some(self.context.clone()),
        };
        let answered = on_daemon!(self, |api| api.answer_approval(request.clone()).await)?;
        Ok(Answered {
            approval: answered.approval.unwrap_or_else(|| approval.clone()),
            applied: answered.applied.unwrap_or_default(),
        })
    }

    /// The approval tool's ask (D10): this session's engine asks to run
    /// `tool_name` with `input_json` (its JSON text), under its request id
    /// `request_id` (claude's `tool_use_id`); answered the approval the
    /// daemon recorded (the same on a retry).
    pub async fn create_approval(
        &self,
        tool_name: &str,
        input_json: &str,
        request_id: &str,
    ) -> Result<v1::Approval, CallError> {
        let me = self.session().ok_or_else(|| {
            CallError::Refused(Rejection::Api(ApiRejection::NameInvalid {
                name: String::new(),
                reason: "shape".to_string(),
            }))
        })?;
        let request = v1::CreateApprovalRequest {
            parent: self.project.to_string(),
            session: me.uid(),
            engine_request_id: request_id.to_string(),
            tool_name: tool_name.to_string(),
            input_json: input_json.to_string(),
            request_id: (self.ids)(),
        };
        on_daemon!(self, |api| api.create_approval(request.clone()).await)
    }

    /// The approval tool's wait (S27): the approval named `name`, once it
    /// is settled, waited for until `until` (U5: one instant, so a wait
    /// retried on a new daemon ends when the first would have).
    pub async fn wait_approval(
        &self,
        name: &str,
        until: daemon_ports::Until,
    ) -> Result<v1::Approval, CallError> {
        let request = v1::WaitApprovalRequest {
            name: name.to_string(),
        };
        on_daemon!(self, |api| api.wait_approval(request.clone(), until).await)
    }

    /// The approval tool's call cancelled by its engine (claude's
    /// `notifications/cancelled`, a steer): its ask withdrawn, `reason` the
    /// engine's words. Keyed by the ask, so a redelivery is one withdrawal.
    pub async fn withdraw_approval(
        &self,
        approval: &v1::Approval,
        reason: &str,
    ) -> Result<bool, CallError> {
        let (run, request_id) = parse_ask_uid(&approval.uid).ok_or_else(|| {
            CallError::Refused(daemon_api_contract::Rejection::Api(
                daemon_api_contract::ApiRejection::StreamIdInvalid {
                    id: approval.uid.clone(),
                },
            ))
        })?;
        let cover = Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(*run.as_bytes())),
            edition: None,
        };
        let fact = RecordRunAskWithdrawn {
            request_id: request_id.to_string(),
            reason: reason.to_string(),
        };
        let key = format!("ask-withdrawn:{}", approval.uid);
        let book = fact_book(cover, &fact, &key);
        on_daemon!(self, |api| api.record(book.clone()).await)
    }
}

impl<D: Daemons> ApprovalAnswers for Caller<D> {
    async fn list_approvals(
        &self,
        root: Option<&str>,
    ) -> Result<v1::ListApprovalsResponse, CallError> {
        Caller::list_approvals(self, root).await
    }

    async fn approval(&self, target: &AnswerTarget) -> Result<v1::Approval, CallError> {
        Caller::approval(self, target).await
    }

    async fn answer(
        &self,
        approval: &v1::Approval,
        option: &str,
        message: &str,
    ) -> Result<Answered, CallError> {
        Caller::answer_approval(self, approval, option, message).await
    }
}

#[cfg(test)]
#[path = "approvals.test.rs"]
mod tests;
