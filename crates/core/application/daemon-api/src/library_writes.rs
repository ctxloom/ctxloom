//! The library's writes the daemon serves (step 10b U3; protos.md §1.1).
//! A write is, in order:
//!
//! 1. its project resolved and its trees OBSERVED, as a read's are (a
//!    tree outside git, or one git ignores, refuses it);
//! 2. its request id looked up: a write its retry repeats (the same id) is
//!    answered as it was applied, or finished from the step it got to;
//! 3. PLANNED: the use case run over the library's recording ports, which
//!    write nothing (`library_application::write::recording`), and its plan
//!    shaped into the one step it is (`library_station::writes::shape`; more
//!    than one file is `OneChangePerCall`);
//! 4. INTENDED: the step's command (its path, the content ids of what it
//!    writes, the content ids of what the plan READ at the paths it
//!    overwrites or takes away, the evidence) sent under the request id, so
//!    the domain decides it and records `ChangeIntended`;
//! 5. ONE OPERATION: the step made by its atomic operation (U8,
//!    `ctxloom_ports::Operations`: staged under the tree's `state/`, then
//!    renamed in; a removal renamed into its trash slot), a compare-and-
//!    swap on those same ids (the file is re-hashed under a lock and
//!    refused stale when it is not what the plan read), each point it
//!    reaches told to the test-support kill switch (`staged`, `trashed`);
//! 6. RE-OBSERVED: what the step left read back and recorded
//!    (`RecordStepDone`), its `StepApplied` the paths' new etag;
//! 7. answered, with that etag.
//!
//! A preview (`validate_only`) is step 1 and the use case's preview alone:
//! nothing is intended or written, and its etag names what the plan read at
//! the paths its apply would change (`Shape::etag`); an apply that names it
//! is refused `PlanStale` when its own plan read other content.

use std::sync::Arc;

use client_args::Flags;
use daemon_proto::v1;
use library_api::served_writes::Wrote;
use library_application::{Library, Outcome};
use library_checkout::End;
use library_station::export_source;
use library_station::writes;
use library_tree::TreeName;
use run_ports::Edge;

use crate::library_reads::read_error;
use crate::server::Api;
use daemon_api_contract::{ApiError, ApiRefusal, LibraryWriteRequest};

/// A test-support point of a write the daemon may be killed at (the
/// `test-die-at` switch): the wiring's, called with the point's word.
pub type DiesAt = Arc<dyn Fn(&str) + Send + Sync>;

pub(crate) use library_station::{landing_of, Landing, Made};

/// A pipeline failure as the API's, one-to-one.
pub(crate) fn api_error(error: library_station::StationError) -> ApiError {
    use library_station::StationError;
    match error {
        StationError::Failed { detail } => ApiError::Failed { detail },
        StationError::Diagnosed { code, args } => ApiError::Diagnosed {
            code,
            args: args
                .into_iter()
                .map(|(name, value)| v1::NeedArg { name, value })
                .collect(),
        },
        StationError::Refused(rejection) => refused(&rejection),
        StationError::Rejected(rejected) => ApiError::Refused(ApiRefusal::rejected(&rejected)),
        StationError::RequestIdInvalid(invalid) => ApiError::request_id_invalid(invalid),
        StationError::Refusal {
            status,
            type_url,
            value,
        } => ApiError::Refused(ApiRefusal {
            code: status,
            refusal: angzarr_embedded::Any { type_url, value },
        }),
        StationError::Unimplemented { method } => ApiError::Unimplemented { method },
    }
}

pub(crate) fn notice_of(notice: &library_station::StationNotice) -> v1::Notice {
    v1::Notice {
        code: coded_diagnostic::Diagnostic::code(notice).to_string(),
        args: run_control::client::flat_args(notice),
        text: notice.to_string(),
    }
}

fn refused(rejection: &library_tree::LibraryTreeRejection) -> ApiError {
    ApiError::Refused(crate::library_refusal(rejection))
}

/// The daemon's `Libraries` as the station's port: its errors cross the
/// station unchanged.
struct Opens<'a>(&'a dyn crate::library_reads::Libraries);

impl library_station::LibraryAccess for Opens<'_> {
    fn read(
        &self,
        dir: &str,
        env: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), library_station::StationError> {
        self.0.read(dir, env, read).map_err(station_error)
    }
}

/// An API error as the station says it, losing nothing: a refusal keeps its
/// status and its packed message, a diagnostic its code and args.
pub(crate) fn station_error(error: ApiError) -> library_station::StationError {
    use library_station::StationError;
    match error {
        ApiError::Refused(ApiRefusal { code, refusal }) => StationError::Refusal {
            status: code,
            type_url: refusal.type_url,
            value: refusal.value,
        },
        ApiError::Failed { detail } => StationError::Failed { detail },
        ApiError::Diagnosed { code, args } => StationError::Diagnosed {
            code,
            args: args.into_iter().map(|arg| (arg.name, arg.value)).collect(),
        },
        ApiError::Unimplemented { method } => StationError::Unimplemented { method },
    }
}

/// The station's pipeline over `$api`'s observations (the recording port),
/// its files and its log, bound as `$pipeline` (a macro, because it borrows
/// locals of the call that makes it).
macro_rules! station_pipeline {
    ($api:expr, $pipeline:ident) => {
        let (recording, scanner) = $api.station_parts()?;
        let (dies_at, say) = (|p: &str| $api.dies_at(p), |l: &str| $api.say(l));
        let $pipeline = library_station::Pipeline {
            recording,
            scanner,
            operations: recording.operations().cloned(),
            vcs: recording.vcs().cloned(),
            dies_at: &dies_at,
            say: &say,
        };
    };
}

impl<E: Edge + 'static> Api<E> {
    /// Serve the write `request`, its use case `plan` (given whether it is
    /// to apply: false for a preview), recorded as `verb` (step 10b U3).
    pub(crate) async fn library_write<Q: LibraryWriteRequest, T>(
        &self,
        request: &Q,
        verb: &str,
        plan: impl Fn(&Library, &Flags, bool) -> Outcome<T>,
    ) -> Result<Wrote<T>, ApiError> {
        self.open()?;
        self.write_planned(request, verb, plan).await
    }

    /// The write `request` served as [`Api::library_write`] serves it,
    /// whether or not the daemon is open: a write that follows from work it
    /// already took (a distill's, once its run ended) is made while it
    /// drains too.
    pub(crate) async fn write_planned<Q: LibraryWriteRequest, T>(
        &self,
        request: &Q,
        verb: &str,
        plan: impl Fn(&Library, &Flags, bool) -> Outcome<T>,
    ) -> Result<Wrote<T>, ApiError> {
        let (site, trees) = self.write_site(request).await?;
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let mut notices: Vec<v1::Notice> = trees.notices.iter().map(notice_of).collect();
        let request_id = request.request_id();
        let known = (!request_id.is_empty())
            .then(|| observations.known(request_id))
            .flatten();
        if let Some(before) = answered_before(
            (&trees, observations),
            (request_id, known.as_ref()),
            &site.parent,
            &mut notices,
        ) {
            return before;
        }
        let apply = !request.validate_only();
        let (answer, shaped, outside) = {
            let planned = self.planned(&site, apply, &plan)?;
            let said = planned.outcome.notices.iter();
            notices.extend(said.map(run_control::client::notice_of));
            let answer = planned.outcome.result.map_err(|error| read_error(&error));
            (answer, planned.shaped, planned.outside)
        };
        let answer = answer?;
        let shaped = shaped.map_err(|rejection| refused(&rejection))?;
        if let Some(outside) = outside {
            let destination = outside.0.clone();
            let wrote = self.made_outside(&site, apply, outside, (answer, notices))?;
            if apply && !request_id.is_empty() {
                self.record_export(&site, (&trees, request), &destination)
                    .await?;
            }
            if apply {
                // Made and recorded, not yet answered: the kill point every
                // write's retry is forced at.
                self.dies_at("done");
            }
            return Ok(wrote);
        }
        let Some(shaped) = shaped else {
            // A preview, or a write that changes nothing: nothing to intend.
            return Ok(Wrote {
                tree: String::new(),
                answer: Some(answer),
                applied: false,
                etag: String::new(),
                at: String::new(),
                parent: site.parent.clone(),
                notices,
                source: String::new(),
            });
        };
        let landing = landing_of(&trees.seen, shaped.lands).ok_or_else(|| ApiError::Failed {
            detail: "the tree this write lands in was not observed".to_string(),
        })?;
        let path = shaped.shape.path().to_string();
        let at = format!("{}/{path}", landing.site.tree());
        if !apply {
            return Ok(Wrote {
                tree: landing.observed.tree.to_string(),
                answer: Some(answer),
                applied: false,
                etag: shaped.shape.etag(),
                at,
                parent: site.parent.clone(),
                notices,
                source: String::new(),
            });
        }
        let pending = known.as_ref().and_then(|known| match known.end {
            End::Pending { done } => Some((done, known.intent.steps.clone())),
            _ => None,
        });
        let (etag, trashed) = self
            .carry_out(
                &landing,
                (verb, request.etag()),
                &shaped,
                (request_id, pending),
            )
            .await?;
        notices.extend(trashed);
        Ok(Wrote {
            tree: landing.observed.tree.to_string(),
            answer: Some(answer),
            applied: true,
            etag,
            at,
            parent: site.parent.clone(),
            notices,
            source: String::new(),
        })
    }

    /// Where a write is made, and its trees observed (in any directory: the
    /// library is git-free, owner 2026-11-18).
    pub(crate) async fn write_site<Q: LibraryWriteRequest>(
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
        let trees = observations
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
        Ok((site, trees))
    }

    /// What the station's pipeline is built over: this daemon's observations
    /// (the recording port) and the files it reads back with.
    fn station_parts(
        &self,
    ) -> Result<
        (
            &library_station::Observations<E>,
            Arc<dyn ctxloom_ports::LibraryScanner>,
        ),
        ApiError,
    > {
        let (observations, observers) =
            self.observing.as_ref().ok_or_else(|| ApiError::Failed {
                detail: "this daemon observes no library".to_string(),
            })?;
        Ok((observations, observers.scanner()))
    }

    /// One line of the daemon's log, when it keeps one.
    fn say(&self, line: &str) {
        if let Some(log) = &self.log {
            log.say(line);
        }
    }

    /// The write `shaped` intended and made, step by step (the station's
    /// `Pipeline::carry_out`): the path's new token, and the notices of a
    /// trash's slot.
    pub(crate) async fn carry_out(
        &self,
        landing: &Landing<'_>,
        (verb, etag): (&str, &str),
        shaped: &writes::Shaped,
        (request_id, pending): (&str, Option<(u32, Vec<library_tree::Step>)>),
    ) -> Result<(String, Vec<v1::Notice>), ApiError> {
        station_pipeline!(self, pipeline);
        let (etag, notices) = pipeline
            .carry_out(landing, (verb, etag), shaped, (request_id, pending))
            .await
            .map_err(api_error)?;
        Ok((etag, notices.iter().map(notice_of).collect()))
    }

    /// `intended` sent to `tree` (the station's `Pipeline::send_intent`).
    pub(crate) async fn send_intent(
        &self,
        tree: &TreeName,
        intended: &writes::Intended,
        id: [u8; 16],
    ) -> Result<(), ApiError> {
        station_pipeline!(self, pipeline);
        pipeline
            .send_intent(tree, intended, id)
            .await
            .map_err(api_error)
    }

    /// The intent of the request `request_id` a gone writer left pending,
    /// taken up by this daemon's generation before its retry goes on with
    /// it (the station's recording port).
    pub(crate) async fn resume_intent(
        &self,
        tree: &TreeName,
        request_id: &str,
        steps: &[library_tree::Step],
    ) -> Result<(), ApiError> {
        station_pipeline!(self, pipeline);
        pipeline
            .resume(tree, request_id, steps)
            .await
            .map_err(api_error)
    }

    /// The step `step` (number `at`) of the write `made` makes (the
    /// station's `Pipeline::make_step`).
    pub(crate) async fn make_step(
        &self,
        made: &Made<'_>,
        operations: &dyn ctxloom_ports::Operations,
        (at, step): (u32, &library_tree::Step),
        planned: &writes::Shape,
    ) -> Result<(), ApiError> {
        station_pipeline!(self, pipeline);
        pipeline
            .make_step(made, operations, (at, step), planned)
            .await
            .map_err(api_error)
    }

    /// The use case planned over the recording library at `site`: its
    /// outcome, and what it would write shaped into its one step. A
    /// preview's etag is its apply's path's, so its apply is planned too
    /// (recorded, never performed) to name that path.
    pub(crate) fn planned<T>(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        apply: bool,
        plan: &impl Fn(&Library, &Flags, bool) -> Outcome<T>,
    ) -> Result<library_station::Planned<T>, ApiError> {
        let access = Opens(site.libraries);
        let reading = library_station::Reading {
            access: &access,
            at: &site.at,
            env: &site.env,
        };
        library_station::planned(reading, &site.flags, apply, plan).map_err(api_error)
    }

    /// A write that is a tree outside ctxloom's trees (D2's EXCEPTION): no
    /// step of any tree's stream; made, on an apply, by the user files'
    /// staged NOREPLACE put, whole or not at all.
    fn made_outside<T>(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        apply: bool,
        (dir, files): library_station::Outside,
        (answer, notices): (T, Vec<v1::Notice>),
    ) -> Result<Wrote<T>, ApiError> {
        if apply {
            self.write_outside(site, &dir, &files)?;
        }
        Ok(Wrote {
            tree: String::new(),
            answer: Some(answer),
            applied: apply,
            etag: String::new(),
            at: dir,
            parent: site.parent.clone(),
            notices,
            source: String::new(),
        })
    }

    /// The export `request` made into `destination` recorded on its SOURCE
    /// tree's stream (AIP-155, owner 2026-11-18, night), keyed by its
    /// request id: the observed tree whose library holds the bundle's
    /// manifest (the checkout's first), as git sees it.
    async fn record_export<Q: LibraryWriteRequest>(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        (trees, request): (&library_station::Trees, &Q),
        destination: &str,
    ) -> Result<(), ApiError> {
        let Some((observations, observers)) = self.observing.as_ref() else {
            return Ok(());
        };
        let bundle = library_api::names::bundle_under(&site.parent, request.target())
            .unwrap_or_else(|| request.target().to_string());
        let manifest = format!("{}/{bundle}/bundle.yaml", writes::BUNDLES);
        let scanner = observers.scanner();
        let Some((source, observed)) =
            library_station::tree_holding(trees, scanner.as_ref(), &manifest)
        else {
            return Ok(());
        };
        let request_id = request.request_id();
        let fact = library_tree::RecordBundleExported {
            request_id: request_id.to_string(),
            bundle,
            source: export_source(source.tree(), &manifest),
            destination: destination.to_string(),
        };
        observations
            .send(writes::step_book(
                &observed.tree,
                &fact,
                &format!("export:{request_id}"),
            ))
            .await
            .map(|_| ())
            .map_err(ApiError::failed)
    }

    /// The tree `files` put in at `dir`, outside ctxloom's trees, through
    /// the site's library (its user files).
    fn write_outside(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        dir: &str,
        files: &[ctxloom_ports::Put],
    ) -> Result<(), ApiError> {
        let access = Opens(site.libraries);
        let reading = library_station::Reading {
            access: &access,
            at: &site.at,
            env: &site.env,
        };
        library_station::write_outside(reading, dir, files)
            .map_err(api_error)?
            .map_err(|error| read_error(&error))
    }

    /// The test-support kill point `point` of a write, when the wiring
    /// set one.
    pub(crate) fn dies_at(&self, point: &str) {
        if let Some(dies) = &self.write_dies_at {
            dies(point);
        }
    }
}

/// The answer of a write tried before (the station's `answered_before`), as
/// the API says its failures.
fn answered_before<T>(
    (trees, observations): (
        &library_station::Trees,
        &library_station::Observations<impl Edge + 'static>,
    ),
    tried: (&str, Option<&library_checkout::Known>),
    parent: &str,
    notices: &mut Vec<v1::Notice>,
) -> Option<Result<Wrote<T>, ApiError>> {
    library_station::answered_before((trees, observations), tried, parent, notices)
        .map(|answered| answered.map_err(api_error))
}

#[cfg(test)]
#[path = "write_harness.test.rs"]
pub(crate) mod harness;

#[cfg(test)]
#[path = "library_writes.test.rs"]
mod tests;

#[cfg(test)]
#[path = "write_cas.test.rs"]
mod cas_tests;
