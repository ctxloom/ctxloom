//! The permission asks (step 8 U4, ruling 142), held by their run:
//! `CreateApproval` (D10: the claude ask, which `ctxloom mcp serve` sends and
//! the daemon records on the run with what only it knows), `GetApproval`, `ListApprovals` and `WaitApproval`
//! (the approval tool's wait), each read from the daemon's warm pending
//! approvals; and the client's half: the user's listing and answer
//! (`AnswerApproval` through the coordinator's `HandleSync` on projector
//! `pending-approvals`), and the MCP server's ask, wait and withdrawal.
//!
//! Every approvals call is served while the daemon drains (D6): an ask comes
//! only from a session the daemon already hosts.
//!
//! An ask's name is `ask-<adjective>-<noun>` (D9, Q7), minted outside the
//! core ([`AskNames`]) and claimed in `approval-names` under its ROOT's
//! project (Q-A). A word naming an ask begins `ask-`; any other is the
//! asking session's harp, which names an ask only while exactly one waits
//! (S29): two or more are `daemon-api-contract-approval-ambiguous`, none
//! `daemon-api-contract-approval-none-waiting`, both said here (no service method
//! refuses them).

use std::sync::Arc;

use angzarr_embedded::v1::Cover;
use angzarr_embedded::{Failure, Payload};
use approvals::{ask_name, name_root, ApprovalName, ClaimApprovalName, APPROVAL_NAMES_DOMAIN};
use daemon_proto::v1;
use pending_approvals::PendingApprovals;
use run_ports::Edge;
use runs::{
    ask_key, ask_uid, bounded, claude_options, fact_book, RecordRunAsked, Requester as SessionRef,
    RUN_DOMAIN,
};

use crate::server::Api;
use daemon_api_contract::{ApiError, ApiRefusal};

/// How deep a session tree is walked for its root: past it, the tree is
/// taken to be cut (a session's owner names itself or a loop).
const TREE_DEPTH: usize = 64;

/// Fresh ask names to try, in order: harp-names' two-word mints
/// (`tidy-wren`), minted outside the core.
pub trait AskNames: Send + Sync {
    fn fresh(&self) -> Vec<String>;
}

/// Where the daemon records and reads its asks: the warm pending approvals
/// its kernel keeps (S32), and the names it mints them.
#[derive(Clone)]
pub struct Approving {
    pub index: PendingApprovals,
    pub names: Arc<dyn AskNames>,
}

/// The stream `cover` as the book of its `pages`, read from its start: its
/// next sequence the one after the last page's.
fn book_of(
    cover: &Cover,
    pages: Vec<angzarr_embedded::v1::EventPage>,
) -> angzarr_embedded::v1::EventBook {
    let next = pages.last().map_or(0, |page| {
        page.sequence.as_ref().map_or(0, |at| at.sequence) + 1
    });
    angzarr_embedded::v1::EventBook {
        cover: Some(cover.clone()),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
        ..Default::default()
    }
}

/// The refusal of an answer to an ask the daemon holds none of, made here
/// before any command is sent, under the status its message declares.
pub(crate) fn unknown(ask: &str) -> ApiError {
    ApiRefusal::typed(
        &angzarr_embedded::markup::TypedRefusal::of(&runs::AskUnknown {
            request_id: ask.to_string(),
        }),
        <runs::AskUnknown as runs::Refusal>::REFUSAL_STATUS,
    )
    .into()
}

/// What an ask is recorded with: the session's run, its engine and how long
/// the ask waits.
struct Asking {
    run: String,
    engine: String,
    approval_timeout: std::time::Duration,
}

impl<E: Edge + 'static> Api<E> {
    /// Where its asks are; none, the approvals calls fail.
    pub(crate) fn approving_ports(&self) -> Result<&Approving, ApiError> {
        self.approving.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon records no ask".to_string(),
        })
    }

    /// The session record `session` (its stable id) and its tree's root's,
    /// as the warm index holds them.
    fn tree_of(
        &self,
        session: &str,
    ) -> Result<(session_index::SessionRecord, session_index::SessionRecord), ApiError> {
        let index = self.parts.index.index();
        let record = index.find_by_id(session).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                name: session.to_string(),
            }))
        })?;
        let mut root = record.clone();
        for _ in 0..TREE_DEPTH {
            let Some(owner) = root
                .owner
                .as_ref()
                .and_then(|o| index.find_by_id(&o.session))
            else {
                break;
            };
            root = owner;
        }
        Ok((record, root))
    }

    /// `CreateApproval` (D10): the ask of the session `request.session`,
    /// which the daemon hosts, recorded with its run, engine and
    /// `approval_timeout`, its root and claude's options; its name minted
    /// and claimed under its root's project (Q-A). A retry of the same
    /// (session, request id) is answered the approval it made.
    pub async fn create_approval(
        &self,
        request: v1::CreateApprovalRequest,
    ) -> Result<v1::Approval, ApiError> {
        let approving = self.approving_ports()?.clone();
        if let Some(made) = approving
            .index
            .index()
            .asked_by(&request.session, &request.engine_request_id)
        {
            return Ok(made.resource());
        }
        let (record, root) = self.tree_of(&request.session)?;
        let (child_name, root_name, project) = {
            let index = self.parts.index.index();
            let project = index.project_harp(&root.project_id).map(str::to_string);
            (index.name_of(&record), index.name_of(&root), project)
        };
        let asker = self.recorded_ask(&record).await?.ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::SessionNotHosted {
                name: child_name.clone(),
            }))
        })?;
        let project = project.ok_or_else(|| ApiError::Failed {
            detail: format!("the project {} has no harp", root.project_id),
        })?;
        let uid = ask_uid(&asker.run, &request.engine_request_id);
        let ask = self
            .claim(&approving, &project, &root.project_id, &uid)
            .await?;
        let input = bounded(&request.tool_name, &request.input_json);
        let fact = RecordRunAsked {
            request_id: request.engine_request_id.clone(),
            ask_id: ask.ask.clone(),
            child: SessionRef {
                project_id: record.project_id.clone(),
                session: record.id.clone(),
            },
            engine: asker.engine.clone(),
            root: SessionRef {
                project_id: root.project_id.clone(),
                session: root.id.clone(),
            },
            tool_name: request.tool_name.clone(),
            input_excerpt: input.excerpt,
            input_bytes: input.bytes,
            input_sha256: input.sha256,
            timeout_seconds: u32::try_from(asker.approval_timeout.as_secs()).unwrap_or(u32::MAX),
            options: claude_options(&request.tool_name, &request.input_json),
            name: ask.to_string(),
            child_name,
            root_name,
        };
        let cover = Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&record.id, record.incarnation)),
            edition: None,
        };
        let key = ask_key(&asker.run, &request.engine_request_id);
        match self
            .parts
            .edge
            .record(fact_book(cover.clone(), &fact, &key))
            .await
        {
            Ok(_) => {}
            Err(Failure::Rejected(rejected)) => {
                return Err(
                    ApiRefusal::rejected(&rejected, crate::refusal_status::of(&rejected)).into(),
                )
            }
            Err(other) => return Err(ApiError::failed(other)),
        }
        self.recorded(&cover, &uid).await
    }

    /// What an ask of `record`'s current run is recorded with, from what the streams record: the
    /// run's spec for how long an ask waits, the session's mint for its
    /// engine. None when the session has no
    /// run, or its run was enqueued with no recorded spec (a run from before
    /// the record, or a one-shot the daemon still hosts in memory).
    async fn recorded_ask(
        &self,
        record: &session_index::SessionRecord,
    ) -> Result<Option<Asking>, ApiError> {
        if record.incarnation == 0 {
            return Ok(None);
        }
        let run = runs::run_root(&record.id, record.incarnation);
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(run.clone()),
            edition: None,
        };
        let pages = self
            .parts
            .edge
            .events(&cover, 0)
            .await
            .map_err(ApiError::failed)?;
        let mut spec = None;
        for page in pages {
            let Some(angzarr_embedded::v1::event_page::Body::Event(any)) = page.body else {
                continue;
            };
            if let runs::RunEvent::RunEnqueued(enqueued) =
                runs::RunEvent::from_any(&any).map_err(ApiError::failed)?
            {
                spec = enqueued.spec;
            }
        }
        let Some(seconds) = spec.and_then(|spec| spec.approval_timeout_seconds) else {
            return Ok(None);
        };
        Ok(Some(Asking {
            run: uuid::Uuid::from_slice(&run.value)
                .map(|id| id.hyphenated().to_string())
                .unwrap_or_default(),
            engine: record.engine.clone(),
            approval_timeout: std::time::Duration::from_secs(u64::from(seconds)),
        }))
    }

    /// The ask `uid` of the run stream `cover` names, as its own pages say
    /// it now (the pending approvals' fold of them: one renderer), whatever
    /// the warm index has caught up with yet.
    async fn recorded(&self, cover: &Cover, uid: &str) -> Result<v1::Approval, ApiError> {
        let pages = self
            .parts
            .edge
            .events(cover, 0)
            .await
            .map_err(ApiError::failed)?;
        let book = book_of(cover, pages);
        let mut folded = pending_approvals::ApprovalIndex::new();
        folded.project(&book).map_err(ApiError::failed)?;
        folded
            .by_uid(uid)
            .map(|row| row.resource())
            .ok_or_else(|| ApiError::Failed {
                detail: format!("the run holds no ask {uid} (it may have ended)"),
            })
    }

    /// A fresh ask name claimed for the ask stream `stream` under the
    /// project `project` (its harp; `project_id` its id): the first of the
    /// names offered that no other ask holds.
    async fn claim(
        &self,
        approving: &Approving,
        project: &str,
        project_id: &str,
        uid: &str,
    ) -> Result<ApprovalName, ApiError> {
        let approval = uid.to_string();
        for words in approving.names.fresh() {
            let name = ApprovalName {
                project: project.to_string(),
                ask: ask_name(&words),
            };
            let cover = Cover {
                aggregate: APPROVAL_NAMES_DOMAIN.to_string(),
                root: Some(angzarr_embedded::v1::Uuid::from_bytes(
                    *name_root(&name).as_bytes(),
                )),
                edition: None,
            };
            let claim = ClaimApprovalName {
                project_id: project_id.to_string(),
                ask_id: name.ask.clone(),
                approval: approval.clone(),
            };
            let key = format!("approval-name:{}:{approval}", name.ask);
            match self
                .parts
                .edge
                .handle(sessions::keyed_book(cover, &claim, &key))
                .await
            {
                Ok(_) => return Ok(name),
                Err(Failure::Rejected(_)) => continue,
                Err(other) => return Err(ApiError::failed(other)),
            }
        }
        Err(ApiError::Failed {
            detail: "no ask name offered was free".to_string(),
        })
    }

    /// `GetApproval`: the ask `request.name` names.
    pub async fn get_approval(
        &self,
        request: v1::GetApprovalRequest,
    ) -> Result<v1::Approval, ApiError> {
        let approving = self.approving_ports()?;
        let name = ApprovalName::parse(&request.name).ok_or_else(|| unknown(&request.name))?;
        let row = approving.index.index().named(&name.to_string());
        row.map(|row| row.resource())
            .ok_or_else(|| unknown(&name.ask))
    }

    /// `ListApprovals`: the asks under the project `request.parent` (its
    /// roots'), oldest first; only under the root session `request.root`
    /// when it names one, and only those waiting when `request.waiting`.
    pub async fn list_approvals(
        &self,
        request: v1::ListApprovalsRequest,
    ) -> Result<v1::ListApprovalsResponse, ApiError> {
        let approving = self.approving_ports()?;
        let root = Some(request.root.as_str()).filter(|root| !root.is_empty());
        let approvals = approving
            .index
            .index()
            .listed(&request.parent, root, request.waiting)
            .iter()
            .map(pending_approvals::ApprovalRow::resource)
            .collect();
        Ok(v1::ListApprovalsResponse {
            approvals,
            ..v1::ListApprovalsResponse::default()
        })
    }

    /// `WaitApproval` (S27): the ask `request.name` names, answered once it
    /// is settled, awaited on the approval index's position (a settle is a
    /// fold, which moves it): no thread, no round. It waits as long as its
    /// caller does: a caller that hangs up drops it.
    pub async fn wait_approval(
        &self,
        request: v1::WaitApprovalRequest,
    ) -> Result<v1::Approval, ApiError> {
        let approving = self.approving_ports()?;
        let name = ApprovalName::parse(&request.name).ok_or_else(|| unknown(&request.name))?;
        loop {
            // The position is read before the row, so a settle in between is
            // awaited, not lost.
            let position = approving.index.position();
            let asked = name.to_string();
            let row = approving
                .index
                .read_off_worker(move |index| index.named(&asked))
                .await;
            let row = row.ok_or_else(|| unknown(&name.ask))?;
            if row.state != pending_approvals::State::Waiting {
                return Ok(row.resource());
            }
            approving.index.changed(position).await;
        }
    }
}

#[cfg(test)]
#[path = "approvals.test.rs"]
pub(crate) mod tests;
