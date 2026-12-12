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
use library_station::writes;
use library_station::{Observed, Site};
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

/// What a use case planned: its outcome, its recorded writes shaped, and
/// a tree it writes outside ctxloom's trees, if any (D2's EXCEPTION:
/// `bundle export`).
pub(crate) struct Planned<T> {
    pub(crate) outcome: Outcome<T>,
    pub(crate) shaped: Result<Option<writes::Shaped>, library_tree::LibraryTreeRejection>,
    outside: Option<Outside>,
}

/// A tree written outside ctxloom's trees: its directory and its files.
type Outside = (String, Vec<ctxloom_ports::Put>);

/// A use case's recorded writes.
type Recorded = Vec<library_application::write::recording::Planned>;

/// A use case's recorded writes, a tree it writes outside ctxloom's trees
/// taken aside: one such tree alone is the write (no step, no intent);
/// beside anything else it is more than one change, refused
/// `OneChangePerCall`.
fn outside_of(
    written: Recorded,
) -> (
    Recorded,
    Result<Option<Outside>, library_tree::LibraryTreeRejection>,
) {
    use library_application::write::recording::Planned as Wrote;
    let (outside, inside): (Vec<_>, Vec<_>) = written
        .into_iter()
        .partition(|planned| matches!(planned, Wrote::Outside { .. }));
    let mut trees: Vec<Outside> = outside
        .into_iter()
        .filter_map(|planned| match planned {
            Wrote::Outside { dir, files } => Some((dir, files)),
            _ => None,
        })
        .collect();
    match (trees.len(), inside.is_empty()) {
        (0, _) => (inside, Ok(None)),
        (1, true) => (inside, Ok(trees.pop())),
        _ => {
            let paths = trees.into_iter().map(|(dir, _)| dir).collect();
            (
                Vec::new(),
                Err(library_tree::LibraryTreeRejection::OneChangePerCall { paths }),
            )
        }
    }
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
        let (recording, scanner) = self.station_parts()?;
        let (dies_at, say) = (|p: &str| self.dies_at(p), |l: &str| self.say(l));
        let pipeline = library_station::Pipeline {
            recording,
            scanner,
            dies_at: &dies_at,
            say: &say,
        };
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
        let (recording, scanner) = self.station_parts()?;
        let (dies_at, say) = (|p: &str| self.dies_at(p), |l: &str| self.say(l));
        let pipeline = library_station::Pipeline {
            recording,
            scanner,
            dies_at: &dies_at,
            say: &say,
        };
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
    ) -> Result<(), ApiError> {
        let (recording, _) = self.station_parts()?;
        recording.resume(tree, request_id).await.map_err(
            |library_station::ReadError::Failed(failure)| ApiError::diagnosed(failure.as_ref()),
        )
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
        let (recording, scanner) = self.station_parts()?;
        let (dies_at, say) = (|p: &str| self.dies_at(p), |l: &str| self.say(l));
        let pipeline = library_station::Pipeline {
            recording,
            scanner,
            dies_at: &dies_at,
            say: &say,
        };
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
    ) -> Result<Planned<T>, ApiError> {
        let mut planned = None;
        site.libraries.read(&site.at, &site.env, &mut |library| {
            if planned.is_some() {
                return;
            }
            let (recording, recorder) = library.clone().recording();
            let outcome = plan(&recording, &site.flags, apply);
            let mut written = recorder.take();
            if !apply && outcome.result.is_ok() {
                let (recording, recorder) = library.clone().recording();
                let _ = plan(&recording, &site.flags, true);
                written = recorder.take();
            }
            let (written, outside) = outside_of(written);
            let (shaped, outside) = match outside {
                Ok(outside) => (writes::shape(written), outside),
                Err(rejection) => (Err(rejection), None),
            };
            planned = Some(Planned {
                outcome,
                shaped,
                outside,
            });
        })?;
        planned.ok_or_else(|| ApiError::Failed {
            detail: "the library was not read".to_string(),
        })
    }

    /// A write that is a tree outside ctxloom's trees (D2's EXCEPTION): no
    /// step of any tree's stream; made, on an apply, by the user files'
    /// staged NOREPLACE put, whole or not at all.
    fn made_outside<T>(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        apply: bool,
        (dir, files): Outside,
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
        let holds = |dir: &str| {
            scanner
                .content_ids(dir, &[manifest.as_str()])
                .is_ok_and(|ids| ids.contains_key(&manifest))
        };
        let Some((source, observed)) = trees.seen.iter().find(|(seen, _)| holds(seen.tree()))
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
        let mut made = None;
        site.libraries.read(&site.at, &site.env, &mut |library| {
            if made.is_none() {
                made = Some(library.write_outside(dir, files));
            }
        })?;
        match made {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => Err(read_error(&error)),
            None => Err(ApiError::Failed {
                detail: "the library was not read".to_string(),
            }),
        }
    }

    /// The test-support kill point `point` of a write, when the wiring
    /// set one.
    pub(crate) fn dies_at(&self, point: &str) {
        if let Some(dies) = &self.write_dies_at {
            dies(point);
        }
    }
}

/// Where an export read its bundle's manifest, `manifest` (`/`-separated)
/// under the tree's directory `tree`: spelled as content-fs spells the
/// manifest path the export answered, the directory joined segment by
/// segment, so the platform's separator throughout (AIP-155: a retry answers
/// what the export answered, on Windows too).
fn export_source(tree: &str, manifest: &str) -> String {
    manifest
        .split('/')
        .fold(std::path::PathBuf::from(tree), |path, part| path.join(part))
        .display()
        .to_string()
}

/// The answer of a write tried before under `request_id` (its intent
/// `known`, if any): a write done, from its tree as observed now; an export
/// made, from its record (AIP-155: its destination is there now, which a
/// fresh plan would refuse); one that did not complete, failed. None: plan
/// it (a fresh write, or one owed more steps).
fn answered_before<T>(
    (trees, observations): (
        &library_station::Trees,
        &library_station::Observations<impl Edge>,
    ),
    (request_id, known): (&str, Option<&library_checkout::Known>),
    parent: &str,
    notices: &mut Vec<v1::Notice>,
) -> Option<Result<Wrote<T>, ApiError>> {
    let done = |etag: String, at: String, source: String, notices: Vec<v1::Notice>| Wrote {
        tree: String::new(),
        answer: None,
        applied: true,
        etag,
        at,
        parent: parent.to_string(),
        notices,
        source,
    };
    if let Some(known) = known {
        match known.end {
            End::Done => {
                let (etag, at) = done_before(&trees.seen, known, observations);
                return Some(Ok(done(etag, at, String::new(), std::mem::take(notices))));
            }
            End::Superseded => {
                // An outside change overtook it (step 10c U13): its retry
                // is refused stale, and performs nothing.
                return Some(Err(superseded(&trees.seen, known, observations)));
            }
            End::Failed => {
                return Some(Err(ApiError::Failed {
                    detail: format!("the write {request_id} was tried before and did not complete"),
                }));
            }
            End::Pending { .. } => return None,
        }
    }
    let exported = (!request_id.is_empty())
        .then(|| observations.exported(request_id))
        .flatten()?;
    Some(Ok(done(
        String::new(),
        exported.destination,
        exported.source,
        std::mem::take(notices),
    )))
}

/// The refusal of a retry whose intent was superseded (step 10c U13,
/// protos.md §1.3): `PlanStale` of its first step's path, `expected` what
/// the intent was planned on and `found` what its tree holds there now.
fn superseded(
    seen: &[(Site, Observed)],
    known: &library_checkout::Known,
    observations: &library_station::Observations<impl Edge>,
) -> ApiError {
    let step = known.intent.steps.first();
    let path = step.map(step_path).unwrap_or_default();
    let decided = step.map(planned_on).unwrap_or_default();
    let now = seen
        .iter()
        .find(|(_, observed)| observed.tree.root().value.to_vec() == known.root)
        .map(|(_, observed)| observations.held(&observed.tree).etag_at(&path))
        .unwrap_or_default();
    refused(&library_tree::LibraryTreeRejection::PlanStale {
        path,
        expected: decided,
        found: now,
    })
}

/// The etag of what a recorded step was planned on.
fn planned_on(step: &library_tree::Step) -> String {
    if let Some(replace) = &step.replace {
        return library_tree::etag_of(&[library_tree::DirtyPath {
            path: replace.path.clone(),
            oid: replace.base_oid.clone(),
        }]);
    }
    if let Some(trash) = &step.trash {
        return library_tree::etag_of(&trash.bases);
    }
    step.r#move
        .as_ref()
        .map(|moved| library_tree::etag_of(&moved.bases))
        .unwrap_or_default()
}

/// The token and the place of the path a write already done changed (its
/// retry's answer): from its tree as observed now.
fn done_before(
    seen: &[(Site, Observed)],
    known: &library_checkout::Known,
    observations: &library_station::Observations<impl Edge>,
) -> (String, String) {
    let landing = seen
        .iter()
        .find(|(_, observed)| observed.tree.root().value.to_vec() == known.root);
    landing.map_or_else(Default::default, |(site, observed)| {
        let path = known
            .intent
            .steps
            .first()
            .map(step_path)
            .unwrap_or_default();
        let etag = observations.held(&observed.tree).etag_at(&path);
        (etag, format!("{}/{path}", site.tree()))
    })
}

/// The path a recorded step changes.
fn step_path(step: &library_tree::Step) -> String {
    if let Some(replace) = &step.replace {
        return replace.path.clone();
    }
    if let Some(create) = &step.create {
        return create.path.clone();
    }
    if let Some(trash) = &step.trash {
        return trash.path.clone();
    }
    if let Some(purged) = &step.purge {
        return format!("{}/{}", ctxloom_ports::TRASH_DIR, purged.request_id);
    }
    step.r#move
        .as_ref()
        .map(|moved| moved.from.clone())
        .unwrap_or_default()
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
