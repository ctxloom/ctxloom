//! Other tools' files, written by the daemon (step 10c U10; L15, T26,
//! protos.md §1.1). `project materialize` and `project uninstall`
//! write files that are not the library's: an engine's own context file,
//! settings and hooks, at rest. Such a write is planned where the caller
//! stands (its directory, its environment), writing nothing, then made as
//! ONE retryable sequence on the checkout's stream: each file a step of its
//! own (`ReplaceFile` marked `foreign`), the writer's own record of what it
//! claims FIRST, every path and the content id of what it will hold listed
//! in the intent. Each step, once made, is recorded done, so a write killed
//! between its steps is finished by its retry, from the first step not
//! done; and a re-run converges, for a step whose file already holds what
//! it would write is made by writing nothing.
//!
//! No foreign file is ever observed as the library: it is outside the
//! tree's pathspec, and its step's record is kept apart (the state's
//! `foreign`), never a token a client is given.

use daemon_proto::v1;
use library_checkout::End;
use library_station::writes::Lands;
pub use library_station::ForeignPut;
use library_tree::Step;
use run_ports::Edge;

use crate::library_writes::{api_error, landing_of, notice_of, station_pipeline};
use crate::server::Api;
use daemon_api_contract::ApiError;
use daemon_api_contract::LibraryWriteRequest;

/// What a foreign writer is asked to do.
#[derive(Clone, Copy, Debug)]
pub enum ForeignAsk<'a> {
    Materialize(&'a v1::MaterializeRequest),
    Uninstall,
}

/// A foreign writer's answer, as the API says it.
#[derive(Clone, Debug, PartialEq)]
pub enum ForeignAnswer {
    Materialized(v1::MaterializeResponse),
    Uninstalled(v1::UninstallManageResponse),
}

impl ForeignAnswer {
    /// The answer, `notices` said before what it says itself.
    fn saying(self, notices: Vec<v1::Notice>) -> ForeignAnswer {
        let said = |own: Vec<v1::Notice>| notices.iter().cloned().chain(own).collect();
        match self {
            ForeignAnswer::Materialized(answer) => {
                ForeignAnswer::Materialized(v1::MaterializeResponse {
                    notices: said(answer.notices.clone()),
                    ..answer
                })
            }
            ForeignAnswer::Uninstalled(answer) => {
                ForeignAnswer::Uninstalled(v1::UninstallManageResponse {
                    notices: said(answer.notices.clone()),
                    ..answer
                })
            }
        }
    }
}

/// What a foreign writer planned: its answer, and the files it would leave
/// (its own record first).
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignPlanned {
    pub answer: ForeignAnswer,
    pub files: Vec<ForeignPut>,
}

/// The setup use cases that write other tools' files, run where a process
/// at `dir`, in `env`, under `flags`, would run them, WRITING NOTHING: the
/// wiring's (over a recording store). A use case's own refusal or failure
/// is the call's ([`crate::setup_error`]), so nothing is written.
pub trait ForeignPlans: Send + Sync {
    fn plan(
        &self,
        dir: &str,
        env: &[(String, String)],
        flags: &client_args::Flags,
        ask: ForeignAsk<'_>,
    ) -> Result<ForeignPlanned, ApiError>;
}

impl<E: Edge + 'static> Api<E> {
    /// A foreign writer `ask` served (step 10c U10): observed as a write
    /// is, planned in the caller's place, then made as one sequence of its
    /// files, intended under the request's id and resumed on its retry.
    pub(crate) async fn foreign_write<Q: LibraryWriteRequest>(
        &self,
        request: &Q,
        verb: &str,
        ask: ForeignAsk<'_>,
        dry: bool,
    ) -> Result<ForeignAnswer, ApiError> {
        self.open()?;
        let plans = self.foreign.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon writes no other tool's file".to_string(),
        })?;
        let (site, trees) = self.foreign_site(request).await?;
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let notices: Vec<v1::Notice> = trees.notices.iter().map(notice_of).collect();
        let planned = plans.plan(&site.at, &site.env, &site.flags, ask)?;
        let answer = planned.answer.clone().saying(notices);
        let request_id = request.request_id();
        let known = (!request_id.is_empty())
            .then(|| observations.known(request_id))
            .flatten();
        // A retry of a sequence left pending resumes it though its re-plan
        // plans nothing: what an earlier step did (its record given back
        // first) can leave the plan nothing to say of the files after it.
        let resuming = known
            .as_ref()
            .is_some_and(|known| matches!(known.end, End::Pending { .. }));
        if dry || request.validate_only() || (planned.files.is_empty() && !resuming) {
            return Ok(answer);
        }
        let landing = landing_of(&trees.seen, Lands::Content).ok_or_else(|| ApiError::Failed {
            detail: "the tree a foreign writer records in was not observed".to_string(),
        })?;
        let pending = match known.as_ref().map(|known| &known.end) {
            // A retry of a write done: it wrote what it wrote.
            Some(End::Done) => return Ok(answer),
            Some(End::Failed | End::Superseded) => {
                return Err(ApiError::Failed {
                    detail: format!("the write {request_id} was tried before and did not complete"),
                })
            }
            Some(End::Pending { done }) => known
                .as_ref()
                .map(|known| (*done, known.intent.steps.clone())),
            None => None,
        };
        station_pipeline!(self, pipeline);
        pipeline
            .write_foreign(&landing, verb, request_id, pending, &planned.files)
            .await
            .map_err(api_error)?;
        Ok(answer)
    }

    /// Where a foreign writer writes, and its trees observed, in any
    /// directory (the library is git-free, owner 2026-11-18): another
    /// tool's files are recorded everywhere.
    async fn foreign_site<Q: LibraryWriteRequest>(
        &self,
        request: &Q,
    ) -> Result<(crate::library_reads::ReadSite<'_>, library_station::Trees), ApiError> {
        let (site, project) = self
            .resolve(
                request.target(),
                request.caller_cwd(),
                request.caller_env(),
                request.caller_globals(),
            )
            .await?;
        let (observations, observers) =
            self.observing.as_ref().ok_or_else(|| ApiError::Failed {
                detail: "this daemon observes no library".to_string(),
            })?;
        let observed = observations
            .observe_trees(
                observers.as_ref(),
                project
                    .as_ref()
                    .map(|(name, root)| (name.clone(), root.as_str())),
            )
            .await
            .map_err(|library_station::ReadError::Failed(failure)| {
                ApiError::diagnosed(failure.as_ref())
            })?;
        Ok((site, observed))
    }

    /// The steps of a foreign writer's intent from `start`, each made by its
    /// operation (its content the plan's `files`, or, for a removal the
    /// plan no longer holds, its intent alone) and recorded done.
    /// The foreign step `step` (number `at`) of the write `request_id` (the
    /// station's `Pipeline::foreign_step`).
    pub(crate) async fn foreign_step(
        &self,
        (tree, dir, root): (&library_tree::TreeName, &str, &str),
        (request_id, operations): (&str, &dyn ctxloom_ports::Operations),
        (at, step): (u32, &Step),
        files: &[(String, String, &ForeignPut)],
    ) -> Result<(), ApiError> {
        station_pipeline!(self, pipeline);
        pipeline
            .foreign_step(
                (tree, dir, root),
                (request_id, operations),
                (at, step),
                files,
            )
            .await
            .map_err(api_error)
    }
}

#[cfg(test)]
#[path = "foreign.test.rs"]
mod tests;
