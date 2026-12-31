//! The person's service, over the daemon's [`PersonKeeper`]. It judges nothing of who calls: the daemon's one local server
//! checks the key of the person's service (the daemon's, in its record) before a call gets here, and the agent's door has a key of
//! its own, so a key of the one reaches nothing of the other.
//!
//! Nothing here words anything: a refusal goes out as its reason and names. A call that changes something must have its call
//! id, and the keeper is given it.

use std::sync::Arc;
use std::time::Duration;

use door_proto::agent::v1 as agent;
use door_proto::person::v1 as wire;
use door_proto::person::v1::person_door_server::{PersonDoor, PersonDoorServer};
use prost_types::Timestamp;
use tonic::{Request, Response, Status};
use worker_ports::{
    At, CallId, DoorError, Entry, EntryDetail, EntryKind, PersonFailure, PersonKeeper, Refusal,
    Reply, SettingValue, TurnHow, Way, WorkerName,
};

use crate::error::BadCall;

/// The person's service, made to be added to the daemon's local server (`.add_service(..)`), for `keeper`.
pub fn person_door(keeper: Arc<dyn PersonKeeper>) -> PersonDoorServer<PersonService> {
    PersonDoorServer::new(PersonService { keeper })
        .max_decoding_message_size(door_proto::MAX_MESSAGE)
        .max_encoding_message_size(door_proto::MAX_MESSAGE)
}

/// The service itself; made by [`person_door`].
pub struct PersonService {
    keeper: Arc<dyn PersonKeeper>,
}

// --- what comes in -------------------------------------------------------------------------------------------------------------

fn call_id(id: String) -> Result<CallId, BadCall> {
    if id.is_empty() {
        Err(BadCall::MissingCallId)
    } else {
        Ok(CallId::from(id))
    }
}

fn required(value: String, field: &'static str) -> Result<String, BadCall> {
    if value.is_empty() {
        Err(BadCall::MissingField { field })
    } else {
        Ok(value)
    }
}

fn worker(value: String) -> Result<WorkerName, BadCall> {
    required(value, "worker").map(WorkerName::from)
}

fn way_out(way: Way) -> agent::Way {
    match way {
        Way::Wake => agent::Way::Wake,
        Way::Steer => agent::Way::Steer,
        Way::Urgent => agent::Way::Urgent,
        Way::Interrupt => agent::Way::Interrupt,
    }
}

// --- what goes out -------------------------------------------------------------------------------------------------------------

fn ts(time: At) -> Timestamp {
    let since = time.since_epoch();
    Timestamp {
        seconds: i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(since.subsec_nanos()).unwrap_or(0),
    }
}

fn ts_opt(time: Option<At>) -> Option<Timestamp> {
    time.map(ts)
}

fn kind_out(kind: EntryKind) -> wire::EntryKind {
    match kind {
        EntryKind::Permission => wire::EntryKind::EntryPermission,
        EntryKind::Question => wire::EntryKind::EntryQuestion,
        EntryKind::Request => wire::EntryKind::EntryRequest,
        EntryKind::Agreement => wire::EntryKind::EntryAgreement,
        EntryKind::MayBeLost => wire::EntryKind::EntryMayBeLost,
        EntryKind::GivenUp => wire::EntryKind::EntryGivenUp,
        EntryKind::Notice => wire::EntryKind::EntryNotice,
    }
}

/// A refusal of the port as the door says it on the wire: what a command that works from the files alone also says, in the same words.
#[allow(
    clippy::too_many_lines,
    reason = "one arm for each refusal of the port, each naming the fields that its sentence needs"
)]
pub fn refused(refusal: Refusal) -> wire::Refused {
    use wire::Reason as R;
    let mut out = wire::Refused::default();
    let mut reason = |r: R| out.reason = r as i32;
    match refusal {
        Refusal::NoSuchWorker { worker } => {
            reason(R::NoSuchWorker);
            out.worker = worker;
        }
        Refusal::NoSuchRole { role, roles } => {
            reason(R::NoSuchRole);
            out.role = role;
            out.roles = roles;
        }
        Refusal::NoContainer { role } => {
            reason(R::NoContainer);
            out.role = role;
        }
        Refusal::PromptsOff { role } => {
            reason(R::PromptsOff);
            out.role = role;
        }
        Refusal::NoSuchEntry { entry } => {
            reason(R::NoSuchEntry);
            out.entry = entry;
        }
        Refusal::EntryEnded { entry, since, how } => {
            reason(R::EntryEnded);
            out.entry = entry;
            out.since = Some(ts(since));
            out.how = how;
        }
        Refusal::WrongKind { entry, kinds } => {
            reason(R::WrongKind);
            out.entry = entry;
            out.kinds = kinds.into_iter().map(|k| kind_out(k) as i32).collect();
        }
        Refusal::RoleInvalid {
            role,
            file,
            key,
            allowed,
            problem,
        } => {
            reason(R::RoleInvalid);
            out.role = role;
            out.file = file;
            out.key = key;
            out.allowed = allowed;
            out.problem = problem;
        }
        Refusal::NotAnOption { entry, options } => {
            reason(R::NotAnOption);
            out.entry = entry;
            out.allowed = options;
        }
        Refusal::ModeNotSupported { role, mode } => {
            reason(R::ModeNotSupported);
            out.role = role;
            out.key = mode;
        }
        Refusal::ConfigInvalid {
            file,
            key,
            allowed,
            problem,
        } => {
            reason(R::ConfigInvalid);
            out.file = file;
            out.key = key;
            out.allowed = allowed;
            out.problem = problem;
        }
    }
    out
}

fn path(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn entry(entry: Entry) -> wire::Entry {
    wire::Entry {
        name: entry.name,
        kind: kind_out(entry.kind) as i32,
        from: entry.from.to_string(),
        until: ts_opt(entry.until),
        what: entry.what,
        how: entry.how.unwrap_or_default(),
    }
}

fn entry_detail(detail: EntryDetail) -> wire::show_entry_answer::Shown {
    wire::show_entry_answer::Shown {
        entry: Some(entry(detail.entry)),
        detail: detail.detail,
        options: detail.options,
    }
}

fn done(done: worker_ports::EntryDone) -> wire::entry_answer::Done {
    wire::entry_answer::Done {
        name: done.name,
        waits: done.waits,
        late: done.late,
    }
}

fn duration(time: Duration) -> prost_types::Duration {
    prost_types::Duration {
        seconds: i64::try_from(time.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(time.subsec_nanos()).unwrap_or(0),
    }
}

/// Each reply is `Ok` (the keeper answered, yes or no) or a status (it could not answer now, and the client repeats the call
/// under its id).
fn answered<T, A>(
    reply: Reply<T>,
    yes: impl FnOnce(T) -> A,
    no: impl FnOnce(wire::Refused) -> A,
) -> Result<A, Status> {
    match reply {
        Ok(value) => Ok(yes(value)),
        Err(PersonFailure::Refused(r)) => Ok(no(refused(r))),
        Err(PersonFailure::Unavailable(e)) => Err(unavailable(&e)),
        Err(PersonFailure::NotBuilt(e)) => Err(Status::unimplemented(e.to_string())),
    }
}

fn unavailable(error: &DoorError) -> Status {
    Status::unavailable(error.to_string())
}

#[tonic::async_trait]
impl PersonDoor for PersonService {
    async fn retitle_worker(
        &self,
        request: Request<wire::RetitleWorkerRequest>,
    ) -> Result<Response<wire::RetitleWorkerAnswer>, Status> {
        use wire::retitle_worker_answer::{Answer, Done};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let name = worker(r.worker)?;
        let reply = self
            .keeper
            .retitle_worker(call, name.clone(), r.title)
            .await;
        let answer = answered(
            reply,
            |retitled| {
                Answer::Done(Done {
                    worker: name.to_string(),
                    set: retitled.set,
                    asked: retitled.asked,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::RetitleWorkerAnswer {
            answer: Some(answer),
        }))
    }

    async fn observe_library(
        &self,
        request: Request<wire::ObserveLibraryRequest>,
    ) -> Result<Response<wire::ObserveLibraryAnswer>, Status> {
        use wire::observe_library_answer::{Answer, Done};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let library = required(r.library, "library")?;
        let files = r
            .files
            .into_iter()
            .map(|f| worker_ports::LibraryFile {
                path: f.path,
                id: f.id,
            })
            .collect();
        let reply = self.keeper.observe_library(call, library, files).await;
        let answer = answered(
            reply,
            |seen| Answer::Done(Done { found: seen.found }),
            Answer::Refused,
        )?;
        Ok(Response::new(wire::ObserveLibraryAnswer {
            answer: Some(answer),
        }))
    }

    async fn record_library_change(
        &self,
        request: Request<wire::RecordLibraryChangeRequest>,
    ) -> Result<Response<wire::RecordLibraryChangeAnswer>, Status> {
        use wire::record_library_change_answer::{Answer, Done};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let library = required(r.library, "library")?;
        let change = required(r.change, "change")?;
        let files = r
            .files
            .into_iter()
            .map(|f| worker_ports::LibraryChange {
                file: f.file,
                before: f.before,
                after: f.after,
            })
            .collect();
        let reply = self
            .keeper
            .record_library_change(call, library, change, files)
            .await;
        let answer = answered(
            reply,
            |told| {
                Answer::Done(Done {
                    recorded: told.recorded,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::RecordLibraryChangeAnswer {
            answer: Some(answer),
        }))
    }

    async fn transcript(
        &self,
        request: Request<wire::TranscriptRequest>,
    ) -> Result<Response<wire::TranscriptAnswer>, Status> {
        use wire::transcript_answer::{Answer, Transcribed};
        let reply = self
            .keeper
            .transcript(worker(request.into_inner().worker)?)
            .await;
        let answer = answered(
            reply,
            |transcript| {
                Answer::Transcribed(Transcribed {
                    behind: transcript.behind,
                    turns: transcript
                        .turns
                        .into_iter()
                        .map(|t| wire::Turn {
                            messages: t
                                .messages
                                .into_iter()
                                .map(|m| wire::TurnMessage {
                                    id: m.id.to_string(),
                                    from: m.from.map(|f| f.to_string()).unwrap_or_default(),
                                    way: way_out(m.way) as i32,
                                    text: m.text,
                                    again: m.again,
                                })
                                .collect(),
                            text: t.text,
                            how: match t.how {
                                TurnHow::Answered => wire::TurnHow::TurnAnswered,
                                TurnHow::Failed => wire::TurnHow::TurnFailed,
                                TurnHow::Cut => wire::TurnHow::TurnCut,
                                TurnHow::Limit => wire::TurnHow::TurnLimit,
                            } as i32,
                            cut: t.cut,
                        })
                        .collect(),
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::TranscriptAnswer {
            answer: Some(answer),
        }))
    }

    async fn watch_worker(
        &self,
        request: Request<wire::WatchRequest>,
    ) -> Result<Response<wire::WatchAnswer>, Status> {
        use wire::watch_answer::{Answer, Watched};
        use worker_ports::{WatchCursor, WatchItem};
        let request = request.into_inner();
        let cursor = request.cursor.unwrap_or_default();
        let cursor = WatchCursor {
            begun: cursor.begun,
            after: cursor.after,
            run: cursor.run,
            turn: cursor.turn,
            offset: cursor.offset,
            check: cursor.check,
        };
        let reply = self.keeper.watch(worker(request.worker)?, cursor).await;
        let answer = answered(
            reply,
            |watched| {
                Answer::Watched(Watched {
                    items: watched
                        .items
                        .into_iter()
                        .map(|item| wire::WatchItem {
                            item: Some(match item {
                                WatchItem::Piece(text) => wire::watch_item::Item::Piece(text),
                                WatchItem::Turn { how, text, shown } => {
                                    wire::watch_item::Item::Turn(wire::WatchedTurn {
                                        how: match how {
                                            TurnHow::Answered => wire::TurnHow::TurnAnswered,
                                            TurnHow::Failed => wire::TurnHow::TurnFailed,
                                            TurnHow::Cut => wire::TurnHow::TurnCut,
                                            TurnHow::Limit => wire::TurnHow::TurnLimit,
                                        } as i32,
                                        text,
                                        shown,
                                    })
                                }
                                WatchItem::Left => wire::watch_item::Item::Left(true),
                                WatchItem::Closed => wire::watch_item::Item::Closed(true),
                            }),
                        })
                        .collect(),
                    cursor: Some(wire::WatchCursor {
                        begun: watched.cursor.begun,
                        after: watched.cursor.after,
                        run: watched.cursor.run,
                        turn: watched.cursor.turn,
                        offset: watched.cursor.offset,
                        check: watched.cursor.check,
                    }),
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::WatchAnswer {
            answer: Some(answer),
        }))
    }

    async fn list_inbox(
        &self,
        request: Request<wire::ListInboxRequest>,
    ) -> Result<Response<wire::ListInboxAnswer>, Status> {
        match self.keeper.list_inbox(request.into_inner().ended).await {
            Ok(entries) => Ok(Response::new(wire::ListInboxAnswer {
                entries: entries.into_iter().map(entry).collect(),
            })),
            Err(PersonFailure::Refused(_)) => Err(Status::internal("a list was refused")),
            Err(PersonFailure::Unavailable(e)) => Err(unavailable(&e)),
            Err(PersonFailure::NotBuilt(e)) => Err(Status::unimplemented(e.to_string())),
        }
    }

    async fn show_entry(
        &self,
        request: Request<wire::ShowEntryRequest>,
    ) -> Result<Response<wire::ShowEntryAnswer>, Status> {
        use wire::show_entry_answer::Answer;
        let name = required(request.into_inner().name, "name")?;
        let reply = self.keeper.show_entry(name).await;
        let answer = answered(reply, |d| Answer::Shown(entry_detail(d)), Answer::Refused)?;
        Ok(Response::new(wire::ShowEntryAnswer {
            answer: Some(answer),
        }))
    }

    async fn answer_entry(
        &self,
        request: Request<wire::AnswerEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let reply = self
            .keeper
            .answer_entry(
                call,
                required(r.name, "name")?,
                required(r.answer, "answer")?,
            )
            .await;
        entry_answer(reply)
    }

    async fn resend_entry(
        &self,
        request: Request<wire::ResendEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        entry_answer(
            self.keeper
                .resend_entry(call, required(r.name, "name")?)
                .await,
        )
    }

    async fn dismiss_entry(
        &self,
        request: Request<wire::DismissEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        entry_answer(
            self.keeper
                .dismiss_entry(call, required(r.name, "name")?)
                .await,
        )
    }

    async fn stop_daemon(
        &self,
        request: Request<wire::StopDaemonRequest>,
    ) -> Result<Response<wire::StopDaemonAnswer>, Status> {
        use wire::stop_daemon_answer::{Answer, Stopped};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let reply = self.keeper.stop_daemon(call, r.with_agents).await;
        let answer = answered(
            reply,
            |s| {
                Answer::Stopped(Stopped {
                    ended: s.ended,
                    running: s.running,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::StopDaemonAnswer {
            answer: Some(answer),
        }))
    }

    async fn show_settings(
        &self,
        _: Request<wire::ShowSettingsRequest>,
    ) -> Result<Response<wire::ShowSettingsAnswer>, Status> {
        use wire::show_settings_answer::{Answer, Settings};
        let reply = self.keeper.settings().await;
        let answer = answered(
            reply,
            |settings| {
                Answer::Settings(Settings {
                    settings: settings
                        .into_iter()
                        .map(|s| wire::Setting {
                            name: s.name,
                            file: s.file.map(|f| path(&f)).unwrap_or_default(),
                            value: Some(match s.value {
                                SettingValue::Time(t) => wire::setting::Value::Time(duration(t)),
                                SettingValue::Flag(f) => wire::setting::Value::Flag(f),
                                SettingValue::List(items) => {
                                    wire::setting::Value::List(wire::setting::StringList { items })
                                }
                                SettingValue::Bytes(n) => wire::setting::Value::Bytes(n),
                                SettingValue::Text(t) => wire::setting::Value::Text(t),
                            }),
                        })
                        .collect(),
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::ShowSettingsAnswer {
            answer: Some(answer),
        }))
    }
}

fn entry_answer(
    reply: Reply<worker_ports::EntryDone>,
) -> Result<Response<wire::EntryAnswer>, Status> {
    use wire::entry_answer::Answer;
    let answer = answered(reply, |d| Answer::Done(done(d)), Answer::Refused)?;
    Ok(Response::new(wire::EntryAnswer {
        answer: Some(answer),
    }))
}

#[cfg(test)]
#[path = "person.test.rs"]
mod tests;
