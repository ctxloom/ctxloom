//! `fragment|command distill` served (step 10b; owner ruling 2026-11-18,
//! evening, and 2026-12-17: the CLIENT writes): the DAEMON owns the model
//! call, as a run, and the client writes its answer.
//!
//! 1. The ask, served as a write's preview is (its trees observed, the use
//!    case planned over the recording library, nothing written): what the
//!    model is to be asked (`Library::item_distill_ask`), or that nothing
//!    is (the form fresh and no `force`, or the item `no_distill`), which
//!    is answered at once; and the etag of the form's file, what the plan
//!    read at the path the write will change.
//! 2. The run: a ONE_SHOT on no context (`run --no-context`, OD-38), hosted
//!    as `CreateRun` hosts one, in the caller's directory and environment,
//!    carrying the distill's purpose. The call answers with the run's name,
//!    which the client follows with `WatchRun` to its end. A distill that
//!    was answered and never written (its client gone before it wrote)
//!    is picked up instead: the call answers with THAT run, and no model is
//!    asked again.
//! 3. The write, asked by the client once the run has ended answered: the
//!    same call with the run named (`DistillFragmentRequest.run`), made in
//!    the client's own environment as every library write is (observed,
//!    planned, intended, one atomic Replace, recorded), under a request id
//!    KEYED by the run (`distill:<run>`), so a redelivery is the same write,
//!    a DUPLICATE; against the etag of step 1, so a form changed by hand
//!    meanwhile is refused stale (`PlanStale`). Its plan reads the item
//!    again: a source whose digest moved since the ask is refused
//!    (`library-application-distill-source-moved`). What it came to is
//!    recorded on the run's stream (`RecordDistillWritten`), after which the
//!    run is no longer owed a write.
//!
//! Nothing is held in memory but the host's own thread, and the daemon
//! writes nothing of its own accord: a distill whose client dies between the
//! run's end and its write leaves the run answered and unwritten, which a
//! repeat of the same distill writes.

use crate::answered::Accepted as _;
use std::sync::Arc;

use agent_feed_port::{Gate, Recorded};
use coded_diagnostic::Report;
use daemon_proto::v1;
use exit_code::{Exit, ExitClass};
use library_application::{DistillAsk, ItemDistilled, ItemKind};
use run_control::{HostedEnd, RunControlError};
use run_ports::Edge;

use crate::server::Api;
use daemon_api_contract::ApiError;
use daemon_api_contract::LibraryWriteRequest;

/// The verb a distill's write is recorded under, by its kind.
fn verb(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Fragment => "fragment distill",
        ItemKind::Command => "command distill",
    }
}

pub(crate) use library_api::distill::reference_of;

/// The word a purpose names an item's kind by.
fn kind_word(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Fragment => "fragment",
        ItemKind::Command => "command",
    }
}

/// The kind a purpose's word names.
fn kind_of(word: &str) -> Option<ItemKind> {
    match word {
        "fragment" => Some(ItemKind::Fragment),
        "command" => Some(ItemKind::Command),
        _ => None,
    }
}

/// The key the write that follows from the run `run` is made under: one
/// per run, so the outcome told twice is one write.
pub(crate) fn write_key(run: &str) -> String {
    format!("distill:{run}")
}

/// The request id of the write keyed `key`: its command id, as the
/// policies key theirs (`sessions::command_id`).
fn keyed_request_id(key: &str) -> String {
    let id = sessions::command_id(key);
    uuid::Uuid::from_slice(&id.value)
        .map(|id| id.to_string())
        .unwrap_or_default()
}

/// The content id the file at `path` had when its write was planned, from the
/// plan's etag: the etag of one file is its own id, or, for a file that was not
/// there, the digest of its path with no id (and the base is then none).
fn base_oid_of(etag: &str, path: &str) -> String {
    let absent = library_tree::etag_of(&[library_tree::DirtyPath {
        path: path.to_string(),
        oid: String::new(),
    }]);
    match etag == absent {
        true => String::new(),
        false => etag.to_string(),
    }
}

/// The ask `reference` of `kind` is planned as: what the model is to be asked, or that nothing
/// is. On an apply its write is planned too (recorded, never made) to name the path it
/// changes, so the ask's etag is that path's.
fn planned_ask(
    library: &library_application::Library,
    flags: &client_args::Flags,
    apply: bool,
    (kind, reference, force): (ItemKind, &str, bool),
) -> library_application::Outcome<DistillAsk> {
    let ask = library.item_distill_ask(flags, kind, reference, force);
    if let (true, Ok(DistillAsk::Model(model))) = (apply, &ask.result) {
        let probe = library.item_distilled(flags, kind, reference, (&model.digest, &model.request));
        if let Err(error) = probe.result {
            return library_application::Outcome {
                result: Err(error),
                notices: ask.notices,
            };
        }
    }
    ask
}

/// What a distill run is FOR, as its enqueue records it: the item `asked` names, the source's
/// digest and the form's path, and the form's etag at the ask and the tree the plan lands in.
/// Where an answer's replacement is addressed (`DistillAnswered`): the tree, the form's path
/// there and the content id the file has now (what the replacement is judged fresh against).
fn purpose_of(
    asked: &Asked,
    (digest, path): (&str, &str),
    (etag, tree): (&str, &str),
) -> runs::DistillPurpose {
    runs::DistillPurpose {
        reference: asked.write.name.clone(),
        kind: kind_word(asked.kind).to_string(),
        digest: digest.to_string(),
        etag: etag.to_string(),
        cwd: asked
            .write
            .caller
            .as_ref()
            .map(|c| c.cwd.clone())
            .unwrap_or_default(),
        tree: tree.to_string(),
        base_oid: base_oid_of(etag, path),
        path: path.to_string(),
    }
}

/// A distill's write, as the daemon serves it: the ask's preview, and the
/// reaction's apply. Its own type, so it carries the etag the ask
/// answered, which a distill request does not.
#[derive(Clone, Debug, Default)]
pub(crate) struct ItemWrite {
    pub(crate) name: String,
    /// Its caller, as the distill request carried it.
    pub(crate) caller: Option<v1::Caller>,
    pub(crate) request_id: String,
    pub(crate) validate_only: bool,
    pub(crate) etag: String,
}

impl daemon_proto::Carries for ItemWrite {
    const CALLER: bool = true;
    fn caller(&self) -> Option<&v1::Caller> {
        self.caller.as_ref()
    }
    fn caller_field(&mut self) -> Option<&mut Option<v1::Caller>> {
        Some(&mut self.caller)
    }
}

impl daemon_proto::CarriesMut for ItemWrite {
    fn caller_slot(&mut self) -> &mut Option<v1::Caller> {
        &mut self.caller
    }
}

impl LibraryWriteRequest for ItemWrite {
    fn target(&self) -> &str {
        &self.name
    }
    fn set_target(&mut self, target: String) {
        self.name = target;
    }
    fn set_request_id(&mut self, id: String) {
        self.request_id = id;
    }
    fn request_id(&self) -> &str {
        &self.request_id
    }
    fn validate_only(&self) -> bool {
        self.validate_only
    }
    fn etag(&self) -> &str {
        &self.etag
    }
}

/// What a distill call asks: the item, whether to distill a fresh form
/// again, and where and in what its caller runs.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    /// The client's id for the distill (AIP-155), empty when it named none.
    pub(crate) request_id: String,
    pub(crate) kind: ItemKind,
    pub(crate) write: ItemWrite,
    pub(crate) force: bool,
    /// The run whose recorded answer is to be written (its resource name);
    /// empty for the ask.
    pub(crate) run: String,
}

impl Asked {
    fn of_fragment(request: &v1::DistillFragmentRequest) -> Asked {
        Asked {
            request_id: request.request_id.clone(),
            kind: ItemKind::Fragment,
            write: ItemWrite {
                name: request.name.clone(),
                caller: request.caller.clone(),
                ..ItemWrite::default()
            },
            force: request.force,
            run: request.run.clone(),
        }
    }

    fn of_command(request: &v1::DistillCommandRequest) -> Asked {
        Asked {
            request_id: request.request_id.clone(),
            kind: ItemKind::Command,
            write: ItemWrite {
                name: request.name.clone(),
                caller: request.caller.clone(),
                ..ItemWrite::default()
            },
            force: request.force,
            run: request.run.clone(),
        }
    }
}

/// A run's end in `report`, exiting `exit`.
fn hosted(report: Report, exit: Exit) -> RunControlError {
    RunControlError::Hosted(Box::new(HostedEnd {
        report,
        exit,
        refusals: Vec::new(),
    }))
}

/// The end of a run whose write was not made for `error`: a refusal said
/// in its own diagnostic, a decline; anything else a failure.
pub(crate) fn unwritten(error: &ApiError) -> RunControlError {
    match error {
        ApiError::Refused(refused) => hosted(
            daemon_api_contract::rejection_of(&refused.refusal)
                .map_or_else(|| Report::of(error), |rejection| rejection.report()),
            Exit::REFUSED,
        ),
        other => hosted(Report::of(other), Exit::FAILED),
    }
}

/// What a distill call answers: the item's distillation as asked, the run
/// that asks the model (empty when nothing is asked), and what was said.
#[derive(Clone, Debug)]
pub(crate) struct Distilling {
    pub(crate) done: ItemDistilled,
    pub(crate) run: String,
    pub(crate) notices: Vec<v1::Notice>,
}

/// A run that came to no answer is a distill that failed, its cause the
/// run's end: `end` said as the distill of `reference` failing.
pub(crate) fn failed_end(reference: &str, end: v1::RunEnd) -> v1::RunEnd {
    let Some(cause) = run_control::client::error_of(&end) else {
        return end;
    };
    let failed = hosted(
        Report::of(&library_application::AppError::DistillFailed {
            reference: reference_of(reference),
            cause: Report::of(&cause),
        }),
        cause.exit(),
    );
    run_control::client::end_of(&failed)
}

impl<E: Edge + 'static> Api<E> {
    /// Record that the distiller of `request_id` is handed (rule 6, D28):
    /// on its own stream, keyed `distill-run:<request_id>`, BEFORE the run
    /// is launched. The token to launch when this was the first recording;
    /// none for a DUPLICATE, which launches nothing.
    pub(crate) async fn hand_distill(
        &self,
        request_id: &str,
    ) -> Result<Option<Recorded>, ApiError> {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: distill_runs::DISTILL_RUN_DOMAIN.to_string(),
            root: Some(distill_runs::distill_run_root(request_id)),
            edition: None,
        };
        let key = distill_runs::distill_run_key(request_id);
        let answered = self
            .parts
            .edge
            .record(sessions::fact_book(
                cover,
                &distill_runs::RecordDistillHanded {},
                &key,
            ))
            .await
            .map_err(ApiError::failed)?;
        Ok(Recorded::answered(Gate::OneShotHanded, answered.delivery()))
    }

    /// `DistillFragment`.
    pub async fn distill_fragment(
        &self,
        request: v1::DistillFragmentRequest,
    ) -> Result<v1::DistillFragmentResponse, ApiError> {
        if request.clear {
            return Err(ApiError::Unimplemented {
                method: "DistillFragment(clear)".to_string(),
            });
        }
        let distilling = self.distill(Asked::of_fragment(&request)).await?;
        Ok(library_api::distill::fragment_response(
            &request.name,
            &distilling.done,
            distilling.run,
            distilling.notices,
        ))
    }

    /// `DistillCommand`.
    pub async fn distill_command(
        &self,
        request: v1::DistillCommandRequest,
    ) -> Result<v1::DistillCommandResponse, ApiError> {
        if request.clear {
            return Err(ApiError::Unimplemented {
                method: "DistillCommand(clear)".to_string(),
            });
        }
        let distilling = self.distill(Asked::of_command(&request)).await?;
        Ok(library_api::distill::command_response(
            &request.name,
            &distilling.done,
            distilling.run,
            distilling.notices,
        ))
    }

    /// The distill `asked`: answered at once when nothing is to be asked,
    /// else its model asked as a hosted run that reacts with the write.
    async fn distill(&self, asked: Asked) -> Result<Distilling, ApiError> {
        // The write of an answer the daemon already took is made while it drains too.
        if !asked.run.is_empty() {
            return self.write_answer(asked).await;
        }
        self.open()?;
        let one_shots = Arc::clone(self.one_shots()?);
        let (kind, force) = (asked.kind, asked.force);
        let reference = reference_of(&asked.write.name);
        let preview = ItemWrite {
            validate_only: true,
            ..asked.write.clone()
        };
        // The ask, as a preview: its apply is planned too (recorded, never
        // made) to name the path it changes, so its etag is that path's.
        let previewed = self
            .library_write(&preview, verb(kind), |library, flags, apply| {
                planned_ask(library, flags, apply, (kind, &reference, force))
            })
            .await?;
        let notices = previewed.notices.clone();
        let model = match previewed.answer {
            Some(DistillAsk::Model(model)) => model,
            Some(DistillAsk::Done(done)) => {
                return Ok(Distilling {
                    done,
                    run: String::new(),
                    notices,
                })
            }
            None => {
                return Err(ApiError::Failed {
                    detail: "the distill was answered with nothing".to_string(),
                })
            }
        };
        // Answered and never written (its client gone before it wrote): that run's answer is
        // what the repeat writes, and no model is asked again.
        if let Some(root) = self.unwritten_distill(
            &asked.write.name,
            kind_word(kind),
            &model.digest,
            &previewed.etag,
        ) {
            return Ok(Distilling {
                done: model.done,
                run: format!("{}/runs/{root}", previewed.parent),
                notices,
            });
        }
        let run_request = v1::CreateRunRequest {
            parent: previewed.parent.clone(),
            mode: v1::run::Mode::OneShot as i32,
            prompt: model.request.clone(),
            no_context: true,
            // What a listing calls the run, so its session is not named for
            // its system prompt.
            title: format!("distill: {} {}", kind_word(kind), asked.write.name),
            caller: asked.write.caller.clone(),
            ..v1::CreateRunRequest::default()
        };
        let mut host = self.one_shot_request(&run_request).await?;
        // The agent the config names for distilling runs it, in its caller's
        // environment as ever; none named, distilling is off and says so.
        self.run_as_infrastructure(&mut host, library_application::Function::Distilling)?;
        // The write follows from the run's recorded answer, by this purpose,
        // so it survives a daemon that restarts (owner 2026-11-28).
        host.request.distill = Some(purpose_of(
            &asked,
            (&model.digest, &model.done.path),
            (&previewed.etag, &previewed.tree),
        ));
        // Recorded BEFORE the run is launched (rule 6, D28): a resend of this
        // request, or a daemon that restarts, launches no second distiller.
        let request_id = sessions::request_id(&asked.request_id)
            .map_err(ApiError::request_id_invalid)?
            .to_string();
        let Some(handed) = self.hand_distill(&request_id).await? else {
            return Ok(Distilling {
                done: model.done,
                run: String::new(),
                notices,
            });
        };
        let run = crate::runs::run_created(&run_request, one_shots.create_handed(handed, host));
        if let Some(end) = run.end.as_ref() {
            let error = run_control::client::error_of(end);
            return Err(error.map_or_else(
                || ApiError::Failed {
                    detail: "the distill's run ended before it was placed".to_string(),
                },
                |error| ApiError::diagnosed(&error),
            ));
        }
        let mut notices = notices;
        notices.extend(run.notices.iter().cloned());
        Ok(Distilling {
            done: model.done,
            run: run.name,
            notices,
        })
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The run, as its root's text, of a distill of the item `reference` of `kind` asked when
    /// its source's digest was `digest` and its form's etag `etag`, that was answered and never
    /// written: none when there is not one.
    pub(crate) fn unwritten_distill(
        &self,
        reference: &str,
        kind: &str,
        digest: &str,
        etag: &str,
    ) -> Option<String> {
        self.parts
            .board
            .board()
            .distills_unwritten(reference, kind, digest, etag)
            .into_iter()
            .next()
    }

    /// The answer the distill run `run` (its root's text) recorded, as its own stream says it:
    /// what is written, to which item, against which etag. Refused when the run is not found,
    /// and, coded, when it recorded none.
    pub(crate) async fn answered_distill(
        &self,
        run: &str,
    ) -> Result<runs::DistillAnswered, ApiError> {
        let root = uuid::Uuid::parse_str(run).map_err(|_| crate::runs::not_found(run))?;
        let cover = angzarr_embedded::v1::Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let pages = self
            .parts
            .edge
            .events(&cover, 0)
            .await
            .map_err(ApiError::failed)?;
        if pages.is_empty() {
            return Err(crate::runs::not_found(run));
        }
        for page in pages {
            let Some(angzarr_embedded::v1::event_page::Body::Event(any)) = page.body else {
                continue;
            };
            if let runs::RunEvent::DistillAnswered(answered) =
                <runs::RunEvent as angzarr_embedded::Payload>::from_any(&any)
                    .map_err(ApiError::failed)?
            {
                return Ok(answered);
            }
        }
        Err(ApiError::diagnosed(
            &library_application::AppError::DistillUnanswered {
                run: run.to_string(),
            },
        ))
    }

    /// The write of the answer the run `asked.run` recorded, asked by the client that
    /// followed it (owner 2026-12-17: the client writes): the answer written as the item's
    /// distilled form, in the client's environment, under the request id keyed by the run and
    /// against the etag of the ask, and what it came to recorded on the run's stream
    /// (`RecordDistillWritten`). A write refused is recorded as refused, then told.
    async fn write_answer(&self, asked: Asked) -> Result<Distilling, ApiError> {
        let root = crate::runs::run_of(&asked.run).to_string();
        let answered = self.answered_distill(&root).await?;
        let kind = kind_of(&answered.kind).ok_or_else(|| ApiError::Failed {
            detail: format!("a distill of the kind {}", answered.kind),
        })?;
        let write = ItemWrite {
            name: answered.reference.clone(),
            caller: asked.write.caller.clone(),
            request_id: keyed_request_id(&write_key(&root)),
            validate_only: false,
            etag: answered.etag.clone(),
        };
        let reference = reference_of(&write.name);
        let (digest, answer) = (answered.digest.as_str(), answered.answer.as_str());
        let wrote = self
            .write_planned(&write, verb(kind), |library, flags, _| {
                library.item_distilled(flags, kind, &reference, (digest, answer))
            })
            .await;
        let outcome = wrote
            .as_ref()
            .map(|wrote| wrote.notices.clone())
            .map_err(Clone::clone);
        self.record_outcome(&root, &outcome).await?;
        let wrote = wrote?;
        let done = wrote.answer.ok_or_else(|| ApiError::Failed {
            detail: "the distill's write was answered with nothing".to_string(),
        })?;
        Ok(Distilling {
            done,
            run: asked.run,
            notices: wrote.notices,
        })
    }

    /// What a distill's write came to, recorded on its run's stream
    /// (`RecordDistillWritten`): the notices it said, or the end its refusal
    /// made of it; once, keyed by the run.
    pub(crate) async fn record_outcome(
        &self,
        run: &str,
        wrote: &Result<Vec<v1::Notice>, ApiError>,
    ) -> Result<(), ApiError> {
        let (end, notices) = match wrote {
            Ok(notices) => (Vec::new(), notices.clone()),
            Err(error) => {
                let end = run_control::client::end_of(&unwritten(error));
                (prost::Message::encode_to_vec(&end), Vec::new())
            }
        };
        let fact = runs::RecordDistillWritten {
            end,
            notices: notices.iter().map(prost::Message::encode_to_vec).collect(),
        };
        let root = uuid::Uuid::parse_str(run).map_err(ApiError::failed)?;
        let cover = angzarr_embedded::v1::Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        self.parts
            .edge
            .record(sessions::fact_book(cover, &fact, &format!("distill:{run}")))
            .await
            .map(|_| ())
            .map_err(ApiError::failed)
    }
}

#[cfg(test)]
#[path = "distill.test.rs"]
mod tests;
