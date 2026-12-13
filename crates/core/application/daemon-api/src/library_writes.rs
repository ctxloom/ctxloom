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

pub(crate) use station_pipeline;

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
        station_pipeline!(self, pipeline);
        let access = Opens(site.libraries);
        let at = library_station::WriteSite {
            pipeline: &pipeline,
            reading: library_station::Reading {
                access: &access,
                at: &site.at,
                env: &site.env,
            },
            parent: &site.parent,
            trees: &trees,
        };
        let ask = library_station::WriteAsk {
            request_id: request.request_id(),
            etag: request.etag(),
            verb,
            validate_only: request.validate_only(),
            bundle: library_api::names::bundle_under(&site.parent, request.target())
                .unwrap_or_else(|| request.target().to_string()),
            flags: &site.flags,
        };
        library_station::write(&at, &ask, plan, &|error| station_error(read_error(error)))
            .await
            .map_err(api_error)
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
    pub(crate) fn station_parts(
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
    pub(crate) fn say(&self, line: &str) {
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

    /// The use case planned over the recording library at `site` (the
    /// station's `planned`).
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

    /// The test-support kill point `point` of a write, when the wiring
    /// set one.
    pub(crate) fn dies_at(&self, point: &str) {
        if let Some(dies) = &self.write_dies_at {
            dies(point);
        }
    }
}

/// The answer of a write tried before (the station's `answered_before`), as
/// the API says its failures: what the tests of it call.
#[cfg(test)]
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
