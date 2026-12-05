//! `ListWorktrees` (batch 12, expansive-wiring): a project's scratch
//! worktrees, classified, read where the daemon is the one that runs git
//! (in the caller's environment) and the one that knows the project's
//! sessions. The CLI renders what it answers; it holds no isolation use case.
//! A listing removes nothing, so it is in every build (the removal of a
//! session's worktrees is the destroy's, a `purge` build's).

use std::sync::Arc;

use daemon_proto::v1;
use isolation_application::{IsolationError, Report, Verdict, WorktreeUse};
use run_ports::Edge;
use sessions::ProjectName;

use crate::server::{invalid, Api};
use crate::ApiError;

/// A project's scratch worktrees, by its directory and id (its checkouts are
/// under ctxloom's home, by the id), git run in the caller's environment.
pub trait Scratches: Send + Sync {
    fn worktrees(
        &self,
        project_dir: &str,
        project_id: &str,
        env: &[(String, String)],
    ) -> Box<dyn WorktreeUse + Send>;
}

impl<E: Edge + 'static> Api<E> {
    /// The API listing scratch worktrees through `scratches`.
    #[must_use]
    pub fn scratching(self, scratches: Arc<dyn Scratches>) -> Api<E> {
        Api {
            scratches: Some(scratches),
            ..self
        }
    }

    /// `ListWorktrees`: the scratch worktrees of the sessions of the project
    /// `projects/{project}` (one session's, when `session` names it), each
    /// with the verdict a reap would give it. A project with no recorded
    /// session has none.
    pub(crate) async fn scratch_listing(
        &self,
        request: v1::ListWorktreesRequest,
    ) -> Result<v1::ListWorktreesResponse, ApiError> {
        self.open()?;
        let scratches = self.scratches.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon lists no scratch worktrees".to_string(),
        })?;
        let harp = ProjectName::parse(&request.parent)
            .map_err(|rejection| invalid(&request.parent, &rejection))?
            .harp()
            .to_string();
        let project = {
            let index = self.parts.index.index();
            index
                .records()
                .into_iter()
                .find(|record| index.project_harp(&record.project_id) == Some(harp.as_str()))
        };
        let Some(project) = project else {
            return Ok(v1::ListWorktreesResponse::default());
        };
        let env = crate::library_reads::pairs(request.caller.as_ref().and_then(|c| c.env.as_ref()));
        let session = (!request.session.is_empty()).then_some(request.session.as_str());
        let report = scratches
            .worktrees(&project.project_dir, &project.project_id, &env)
            .worktrees(session, false)
            .map_err(|error: IsolationError| ApiError::diagnosed(&error))?;
        Ok(v1::ListWorktreesResponse {
            worktrees: scratch_rows(&report),
            ..v1::ListWorktreesResponse::default()
        })
    }
}

/// A report's rows, as the API says them.
pub(crate) fn scratch_rows(report: &Report) -> Vec<v1::ScratchWorktree> {
    report
        .worktrees
        .iter()
        .map(|row| v1::ScratchWorktree {
            harp: row.harp.clone(),
            worktree: row.worktree.clone(),
            path: row.path.clone(),
            owner_state: row.owner_state.to_string(),
            verdict: match row.verdict {
                Verdict::Reapable => "reapable",
                Verdict::Reaped => "reaped",
                Verdict::Spared => "spared",
                Verdict::Skipped => "skipped",
            }
            .to_string(),
            reason: row.reason.clone(),
        })
        .collect()
}

#[cfg(test)]
#[path = "worktrees.test.rs"]
mod tests;
