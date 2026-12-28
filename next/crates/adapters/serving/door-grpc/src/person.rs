//! The person's service, over the daemon's [`PersonKeeper`]. It judges nothing of who calls: the daemon's one local server
//! checks the key of the person's service (the daemon's, in its record) before a call gets here, and the agent's door has a key of
//! its own, so a key of the one reaches nothing of the other.
//!
//! Nothing here words anything: a refusal goes out as its reason and names. A call that changes something must have its call
//! id, and the keeper is given it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use door_proto::agent::v1 as agent;
use door_proto::person::v1 as wire;
use door_proto::person::v1::person_door_server::{PersonDoor, PersonDoorServer};
use prost_types::Timestamp;
use seat_ports::{
    At, CallId, DoorError, End, Entry, EntryDetail, EntryKind, PersonFailure, PersonKeeper, Place,
    Refusal, Reply, Role, SeatName, SettingValue, StateKind, TurnHow, Way,
};
use tonic::{Request, Response, Status};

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

fn seat(value: String) -> Result<SeatName, BadCall> {
    required(value, "seat").map(SeatName::from)
}

fn way_in(value: i32) -> Result<Way, BadCall> {
    crate::door::way(value)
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

#[allow(
    clippy::too_many_lines,
    reason = "one arm for each refusal of the port, each naming the fields that its sentence needs"
)]
fn refused(refusal: Refusal) -> wire::Refused {
    use wire::Reason as R;
    let mut out = wire::Refused::default();
    let mut reason = |r: R| out.reason = r as i32;
    match refusal {
        Refusal::SeatInUse {
            seat,
            since,
            orchestrator,
        } => {
            reason(R::SeatInUse);
            out.seat = seat.to_string();
            out.since = Some(ts(since));
            out.orchestrator = orchestrator.map(|o| o.to_string()).unwrap_or_default();
        }
        Refusal::NoSuchSeat { seat } => {
            reason(R::NoSuchSeat);
            out.seat = seat;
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
        Refusal::NotRunning { seat } => {
            reason(R::NotRunning);
            out.seat = seat;
        }
        Refusal::IsClosed { seat } => {
            reason(R::IsClosed);
            out.seat = seat;
        }
        Refusal::HasOpenChildren { seat, children } => {
            reason(R::HasOpenChildren);
            out.seat = seat;
            out.children = children;
        }
        Refusal::NotClearable { seat } => {
            reason(R::NotClearable);
            out.seat = seat;
        }
        Refusal::TooLarge { what, size, limit } => {
            reason(R::TooLarge);
            out.what = what;
            out.size = size;
            out.limit = limit;
        }
        Refusal::IdUsed { id } => {
            reason(R::IdUsed);
            out.id = id;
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

fn not_removed(n: seat_ports::NotRemoved) -> wire::close_seat_answer::NotRemoved {
    wire::close_seat_answer::NotRemoved {
        folder: path(&n.folder),
        why: n.why,
    }
}

fn place(place: Place) -> wire::Place {
    match place {
        Place::Host => wire::Place::Host,
        Place::Container => wire::Place::Container,
    }
}

fn loadout(role: Role) -> wire::Loadout {
    wire::Loadout {
        role: role.name,
        program: role.program,
        model: role.model,
        effort: role.effort,
        settings: role.settings.unwrap_or_default(),
        place: place(role.place) as i32,
        same_folder: role.same_folder,
    }
}

fn started(done: seat_ports::Started) -> wire::Started {
    wire::Started {
        seat: done.seat.to_string(),
        run: done.run.to_string(),
        prompts_off: done.prompts_off,
        order: done.order.map(|order| wire::TerminalOrder {
            seat: order.seat.to_string(),
            run: order.run.to_string(),
            loadout: Some(loadout(order.role)),
            guidance: order.guidance,
            conversation: order.resume.map(|c| c.to_string()).unwrap_or_default(),
            directory: path(&order.directory),
        }),
    }
}

fn path(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn state(state: seat_ports::State) -> wire::State {
    use wire::StateKind as K;
    let kind = match state.kind {
        StateKind::Starting => K::StateStarting,
        StateKind::Working => K::StateWorking,
        StateKind::Idle => K::StateIdle,
        StateKind::WaitsForYou => K::StateWaitsForYou,
        StateKind::StartsAgain => K::StateStartsAgain,
        StateKind::UsageLimit => K::StateUsageLimit,
        StateKind::Stopping => K::StateStopping,
        StateKind::Stopped => K::StateStopped,
        StateKind::GivenUp => K::StateGivenUp,
        StateKind::NotReachable => K::StateNotReachable,
    };
    wire::State {
        kind: kind as i32,
        since: ts_opt(state.since),
        at: ts_opt(state.at),
        tries: state.tries,
        until: ts_opt(state.until),
    }
}

fn row(row: seat_ports::SeatRow) -> wire::SeatRow {
    wire::SeatRow {
        name: row.name.to_string(),
        role: row.role,
        state: Some(state(row.state)),
        orchestrator: row.orchestrator.map(|o| o.to_string()).unwrap_or_default(),
        title: row.title.unwrap_or_default(),
    }
}

fn end(end: End) -> wire::End {
    use wire::EndKind as K;
    let mut out = wire::End::default();
    let kind = match end {
        End::Running => K::EndRunning,
        End::Exited { code } => {
            out.code = code;
            K::EndExited
        }
        End::CrashedSignal { signal } => {
            out.signal = signal;
            K::EndCrashedSignal
        }
        End::CrashedExit { code } => {
            out.code = code;
            K::EndCrashedExit
        }
        End::StoppedBy { seat } => {
            out.who = seat.map(|s| s.to_string()).unwrap_or_default();
            K::EndStoppedBy
        }
        End::CouldNotStart { detail } => {
            out.detail = detail;
            K::EndCouldNotStart
        }
        End::UsageLimit => K::EndUsageLimit,
        End::Cleared => K::EndCleared,
        End::Upgrade => K::EndUpgrade,
        End::RunnerLost => K::EndRunnerLost,
    };
    out.kind = kind as i32;
    out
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

fn done(done: seat_ports::EntryDone) -> wire::entry_answer::Done {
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
        Err(PersonFailure::NoBus(e)) => Err(Status::failed_precondition(e.to_string())),
    }
}

fn unavailable(error: &DoorError) -> Status {
    Status::unavailable(error.to_string())
}

#[tonic::async_trait]
impl PersonDoor for PersonService {
    async fn open_seat(
        &self,
        request: Request<wire::OpenSeatRequest>,
    ) -> Result<Response<wire::OpenSeatAnswer>, Status> {
        use wire::open_seat_answer::Answer;
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let asked = seat_ports::OpenSeat {
            role: required(r.role, "role")?,
            title: Some(r.title).filter(|t| !t.is_empty()),
            directory: PathBuf::from(required(r.directory, "directory")?),
            one_off: r.one_off.then_some(r.text),
        };
        let reply = self.keeper.open_seat(call, asked).await;
        let answer = answered(reply, |s| Answer::Started(started(s)), Answer::Refused)?;
        Ok(Response::new(wire::OpenSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn resume_seat(
        &self,
        request: Request<wire::ResumeSeatRequest>,
    ) -> Result<Response<wire::ResumeSeatAnswer>, Status> {
        use wire::resume_seat_answer::Answer;
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let asked = seat_ports::ResumeSeat {
            seat: seat(r.seat)?,
            directory: PathBuf::from(required(r.directory, "directory")?),
        };
        let reply = self.keeper.resume_seat(call, asked).await;
        let answer = answered(reply, |s| Answer::Started(started(s)), Answer::Refused)?;
        Ok(Response::new(wire::ResumeSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn send_to_seat(
        &self,
        request: Request<wire::SendRequest>,
    ) -> Result<Response<wire::SendAnswer>, Status> {
        use wire::send_answer::{Answer, Sent};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let asked = seat_ports::SendTo {
            seat: seat(r.seat)?,
            way: way_in(r.way)?,
            text: required(r.text, "text")?,
        };
        let reply = self.keeper.send(call, asked).await;
        let answer = answered(
            reply,
            |s| {
                Answer::Sent(Sent {
                    message_id: s.message.to_string(),
                    resumed: s.resumed,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::SendAnswer {
            answer: Some(answer),
        }))
    }

    async fn stop_seat(
        &self,
        request: Request<wire::StopSeatRequest>,
    ) -> Result<Response<wire::StopSeatAnswer>, Status> {
        use wire::stop_seat_answer::{Answer, Asked};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let name = seat(r.seat)?;
        let reply = self.keeper.stop_seat(call, name.clone()).await;
        let answer = answered(
            reply,
            |stopped| {
                Answer::Asked(Asked {
                    seat: name.to_string(),
                    had_run: stopped.had_run,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::StopSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn clear_seat(
        &self,
        request: Request<wire::ClearSeatRequest>,
    ) -> Result<Response<wire::ClearSeatAnswer>, Status> {
        use wire::clear_seat_answer::{Answer, Asked};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let name = seat(r.seat)?;
        let reply = self.keeper.clear_seat(call, name.clone()).await;
        let answer = answered(
            reply,
            |cleared| {
                Answer::Asked(Asked {
                    seat: name.to_string(),
                    had_run: cleared.had_run,
                    waits: cleared.waits,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::ClearSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn retitle_seat(
        &self,
        request: Request<wire::RetitleSeatRequest>,
    ) -> Result<Response<wire::RetitleSeatAnswer>, Status> {
        use wire::retitle_seat_answer::{Answer, Done};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let name = seat(r.seat)?;
        let reply = self.keeper.retitle_seat(call, name.clone(), r.title).await;
        let answer = answered(
            reply,
            |retitled| {
                Answer::Done(Done {
                    seat: name.to_string(),
                    set: retitled.set,
                    asked: retitled.asked,
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::RetitleSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn close_seat(
        &self,
        request: Request<wire::CloseSeatRequest>,
    ) -> Result<Response<wire::CloseSeatAnswer>, Status> {
        use wire::close_seat_answer::{Answer, Closed};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let reply = match r.with_children {
            true => {
                self.keeper
                    .close_seat_with_children(call, seat(r.seat)?)
                    .await
            }
            false => self.keeper.close_seat(call, seat(r.seat)?).await,
        };
        let answer = answered(
            reply,
            |c| {
                Answer::Closed(Closed {
                    seat: c.seat.to_string(),
                    kept_worktree: c.kept_worktree.map(|p| path(&p)).unwrap_or_default(),
                    kept_ignored: c.kept_ignored,
                    not_removed: c.not_removed.map(not_removed),
                    children: c
                        .children
                        .into_iter()
                        .map(|c| wire::close_seat_answer::ClosedChild {
                            seat: c.seat.to_string(),
                            kept_worktree: c.kept_worktree.map(|p| path(&p)).unwrap_or_default(),
                            kept_ignored: c.kept_ignored,
                            not_removed: c.not_removed.map(not_removed),
                        })
                        .collect(),
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::CloseSeatAnswer {
            answer: Some(answer),
        }))
    }

    async fn list_seats(
        &self,
        _: Request<wire::ListSeatsRequest>,
    ) -> Result<Response<wire::ListSeatsAnswer>, Status> {
        match self.keeper.list_seats().await {
            Ok(rows) => Ok(Response::new(wire::ListSeatsAnswer {
                seats: rows.into_iter().map(row).collect(),
            })),
            // A list has no refusal: only a keeper that cannot answer now.
            Err(PersonFailure::Refused(_)) => Err(Status::internal("a list was refused")),
            Err(PersonFailure::Unavailable(e)) => Err(unavailable(&e)),
            Err(PersonFailure::NotBuilt(e)) => Err(Status::unimplemented(e.to_string())),
            Err(PersonFailure::NoBus(e)) => Err(Status::failed_precondition(e.to_string())),
        }
    }

    async fn show_seat(
        &self,
        request: Request<wire::ShowSeatRequest>,
    ) -> Result<Response<wire::ShowSeatAnswer>, Status> {
        use wire::show_seat_answer::{Answer, Shown};
        let reply = self
            .keeper
            .show_seat(seat(request.into_inner().seat)?)
            .await;
        let answer = answered(
            reply,
            |d| {
                Answer::Shown(Shown {
                    row: Some(row(d.row)),
                    folder: path(&d.folder),
                    branch: d.branch,
                    program: d.program,
                    model: d.model,
                    children: d.children.iter().map(ToString::to_string).collect(),
                    runs: d
                        .runs
                        .into_iter()
                        .map(|r| wire::RunLine {
                            number: r.number,
                            since: Some(ts(r.since)),
                            until: ts_opt(r.until),
                            end: Some(end(r.end)),
                        })
                        .collect(),
                })
            },
            Answer::Refused,
        )?;
        Ok(Response::new(wire::ShowSeatAnswer {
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
            .transcript(seat(request.into_inner().seat)?)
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

    async fn watch_seat(
        &self,
        request: Request<wire::WatchRequest>,
    ) -> Result<Response<wire::WatchAnswer>, Status> {
        use seat_ports::{WatchCursor, WatchItem};
        use wire::watch_answer::{Answer, Watched};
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
        let reply = self.keeper.watch(seat(request.seat)?, cursor).await;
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

    async fn wait_stopped(
        &self,
        request: Request<wire::WaitStoppedRequest>,
    ) -> Result<Response<wire::WaitStoppedAnswer>, Status> {
        use wire::wait_stopped_answer::{Answer, Waited};
        let reply = self
            .keeper
            .wait_stopped(seat(request.into_inner().seat)?)
            .await;
        let answer = answered(
            reply,
            |over| Answer::Waited(Waited { over }),
            Answer::Refused,
        )?;
        Ok(Response::new(wire::WaitStoppedAnswer {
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
            Err(PersonFailure::NoBus(e)) => Err(Status::failed_precondition(e.to_string())),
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
    reply: Reply<seat_ports::EntryDone>,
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
