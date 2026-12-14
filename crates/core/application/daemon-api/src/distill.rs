//! `fragment|command distill` served (step 10b; owner ruling 2026-11-18,
//! evening): the DAEMON owns the model call, as a run, and the distilled
//! form's write FOLLOWS from the run's outcome.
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
//!    which the client follows with `WatchRun`.
//! 3. The write, once the run has ended with its answer: made by the effect
//!    that hosts the run (`hosted_oneshots`), through [`Api::write_distilled`].
//!    INTERIM (owner ruling Q2: the runner client writes the file): the file is
//!    still written host-side. The write is served as every library write is
//!    (observed, planned, intended, one atomic Replace, recorded), under a
//!    request id KEYED by the run (`distill:<run>`), so a redelivery is the same
//!    write, a DUPLICATE; against the etag of step 1, so a form changed by hand
//!    meanwhile is refused stale (`PlanStale`). Its plan reads the item again:
//!    a source whose digest moved since the ask is refused
//!    (`library-application-distill-source-moved`), as is an implausibly short
//!    answer. What it came to is recorded on the run's stream
//!    (`RecordDistillWritten`: the end its watchers are told and the notices
//!    the write said), and `WatchRun` of the run waits past the run's own end
//!    for it.
//!
//! Nothing is held in memory but the host's own thread: a daemon that dies
//! between a run's end and its write leaves the run unwritten (the board no
//! longer lists it), and a repeat of the same distill is a new run.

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
                let ask = library.item_distill_ask(flags, kind, &reference, force);
                if let (true, Ok(DistillAsk::Model(model))) = (apply, &ask.result) {
                    let probe = library.item_distilled(
                        flags,
                        kind,
                        &reference,
                        (&model.digest, &model.request),
                    );
                    if let Err(error) = probe.result {
                        return library_application::Outcome {
                            result: Err(error),
                            notices: ask.notices,
                        };
                    }
                }
                ask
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
        host.request.distill = Some(runs::DistillPurpose {
            reference: asked.write.name.clone(),
            kind: kind_word(kind).to_string(),
            digest: model.digest.clone(),
            etag: previewed.etag.clone(),
            cwd: asked
                .write
                .caller
                .as_ref()
                .map(|c| c.cwd.clone())
                .unwrap_or_default(),
            // Where an answer's replacement is addressed (`DistillAnswered`):
            // the tree the plan lands in, the form's path there and the
            // content id the file has now (what the replacement is judged
            // fresh against), and how long what was sent was, which the run
            // judges the answer against: the whole request, so a source's own
            // length is a little less and the floor a little stricter.
            tree: previewed.tree.clone(),
            base_oid: base_oid_of(&previewed.etag, &model.done.path),
            path: model.done.path.clone(),
            source_chars: model.request.chars().count() as u64,
        });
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
    /// The write a distill run's recorded answer is due (INTERIM, owner ruling
    /// Q2: made host-side by the effect that hosts the run): the answer written as the item's distilled form,
    /// under the request id keyed by the run, and what it came to recorded
    /// on the run's stream (`RecordDistillWritten`: the end its watchers are
    /// told, empty when it was written, and the notices the write said).
    pub async fn write_distilled(&self, due: &run_control::DistillDue) -> Result<(), ApiError> {
        let purpose = &due.purpose;
        let kind = kind_of(&purpose.kind).ok_or_else(|| ApiError::Failed {
            detail: format!("a distill of the kind {}", purpose.kind),
        })?;
        let write = ItemWrite {
            name: purpose.reference.clone(),
            caller: Some(v1::Caller {
                cwd: purpose.cwd.clone(),
                ..v1::Caller::default()
            }),
            request_id: keyed_request_id(&write_key(&due.run)),
            validate_only: false,
            etag: purpose.etag.clone(),
        };
        let reference = reference_of(&write.name);
        let (digest, answer) = (purpose.digest.as_str(), due.answer.as_str());
        let wrote = self
            .write_planned(&write, verb(kind), |library, flags, _| {
                library.item_distilled(flags, kind, &reference, (digest, answer))
            })
            .await;
        self.record_outcome(&due.run, wrote.map(|wrote| wrote.notices))
            .await
    }

    /// What a distill's write came to, recorded on its run's stream
    /// (`RecordDistillWritten`): the notices it said, or the end its refusal
    /// makes of the run, which the run's watchers are told.
    pub(crate) async fn record_outcome(
        &self,
        run: &str,
        wrote: Result<Vec<v1::Notice>, ApiError>,
    ) -> Result<(), ApiError> {
        let (end, notices) = match wrote {
            Ok(notices) => (Vec::new(), notices),
            Err(error) => {
                let end = run_control::client::end_of(&unwritten(&error));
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
