//! `WatchApprovals` (`ctxloom run`'s bell): a project's asks, pushed. The
//! tail is told when the approvals the daemon folds move, never on a timer,
//! so a terminal that is idle asks the daemon for nothing.

use daemon_proto::v1;
use pending_approvals::PendingApprovals;

use crate::server::Api;
use daemon_api_contract::ApiError;
use run_ports::Edge;

/// A watched project's asks, as `WatchApprovals` streams them: the list it
/// opened with, then the list each time it differs, awaited as a future (the
/// edge drives it on a task, so a watch parks no thread). It never ends: the
/// edge drops it when its client goes.
pub struct ApprovalTail {
    index: PendingApprovals,
    request: v1::ListApprovalsRequest,
    /// The list last yielded, none before the first.
    last: Option<v1::ListApprovalsResponse>,
    /// Lists an edge's own test serves in place of the index's, then
    /// silence.
    told: Option<std::collections::VecDeque<v1::ListApprovalsResponse>>,
}

impl ApprovalTail {
    /// A tail that tells `lists` in order, then stays silent and open, as an
    /// idle watch does: what an edge's own test serves.
    pub fn told(lists: Vec<v1::ListApprovalsResponse>) -> ApprovalTail {
        ApprovalTail {
            index: PendingApprovals::default(),
            request: v1::ListApprovalsRequest::default(),
            last: None,
            told: Some(lists.into()),
        }
    }

    /// The next list: the first at once, then the next that differs from
    /// the last, awaited on the approval index's position (read before the
    /// list, so a fold in between is not lost). The index is read on the
    /// blocking pool: its lock is taken there, never on an async worker.
    pub async fn next_change(&mut self) -> v1::ListApprovalsResponse {
        if let Some(told) = self.told.as_mut() {
            return match told.pop_front() {
                Some(list) => list,
                None => std::future::pending().await,
            };
        }
        loop {
            let position = self.index.position();
            let request = self.request.clone();
            let listed = self
                .index
                .read_off_worker(move |index| {
                    let root = Some(request.root.as_str()).filter(|root| !root.is_empty());
                    index
                        .listed(&request.parent, root, request.waiting)
                        .iter()
                        .map(pending_approvals::ApprovalRow::resource)
                        .collect::<Vec<_>>()
                })
                .await;
            let listing = v1::ListApprovalsResponse {
                approvals: listed,
                ..v1::ListApprovalsResponse::default()
            };
            if self.last.as_ref() != Some(&listing) {
                self.last = Some(listing.clone());
                return listing;
            }
            self.index.changed(position).await;
        }
    }
}

impl<E: Edge + 'static> Api<E> {
    /// `WatchApprovals`: the asks `request` lists, as a tail that tells the
    /// list as it stands and each change of it.
    pub async fn watch_approvals(
        &self,
        request: v1::WatchApprovalsRequest,
    ) -> Result<ApprovalTail, ApiError> {
        let approving = self.approving_ports()?;
        Ok(ApprovalTail {
            index: approving.index.clone(),
            request: v1::ListApprovalsRequest {
                parent: request.parent,
                root: request.root,
                waiting: request.waiting,
                ..v1::ListApprovalsRequest::default()
            },
            last: None,
            told: None,
        })
    }
}
