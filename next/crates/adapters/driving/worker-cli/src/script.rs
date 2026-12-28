//! A scripted daemon for the tests: it logs each call, and answers what it was given to answer.

use std::sync::Mutex;

use door_proto::person::v1 as wire;
use futures::future::BoxFuture;

use crate::desk::Desk;
use crate::error::CliError;

#[derive(Default)]
pub struct Script {
    pub log: Mutex<Vec<String>>,
    pub seats: Mutex<Vec<wire::SeatRow>>,
    pub entries: Mutex<Vec<wire::Entry>>,
    pub open: Mutex<Option<wire::open_seat_answer::Answer>>,
    pub resume: Mutex<Option<wire::resume_seat_answer::Answer>>,
    pub shown: Mutex<Option<wire::show_seat_answer::Shown>>,
    pub turns: Mutex<Vec<wire::Turn>>,
    /// The transcript is answered as not whole.
    pub behind: Mutex<bool>,
    pub sent: Mutex<Option<wire::send_answer::Answer>>,
    pub not_over: Mutex<bool>,
    /// What a watch is answered, one for each call, oldest first; when none is left the seat is closed. The cursors that were asked with
    /// are noted in the log.
    pub watches: Mutex<std::collections::VecDeque<Result<wire::WatchAnswer, CliError>>>,
    /// The seat answers a stop that it had no run to stop.
    pub no_run: Mutex<bool>,
    pub closed: Mutex<Option<wire::close_seat_answer::Answer>>,
    pub entry: Mutex<Option<wire::entry_answer::Answer>>,
    pub entry_shown: Mutex<Option<wire::show_entry_answer::Answer>>,
    pub settings: Mutex<Vec<wire::Setting>>,
    pub settings_refused: Mutex<Option<wire::Refused>>,
    pub stopped: Mutex<Option<wire::stop_daemon_answer::Stopped>>,
}

impl Script {
    pub fn logged(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn note(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
}

pub fn order(seat: &str, role: &str) -> wire::TerminalOrder {
    wire::TerminalOrder {
        seat: seat.into(),
        run: "run-1".into(),
        loadout: Some(wire::Loadout {
            role: role.into(),
            program: "/bin/agent".into(),
            ..wire::Loadout::default()
        }),
        guidance: String::new(),
        conversation: String::new(),
        directory: "/work".into(),
    }
}

pub fn started(seat: &str, role: &str, prompts_off: bool) -> wire::Started {
    wire::Started {
        seat: seat.into(),
        run: "run-1".into(),
        order: Some(order(seat, role)),
        prompts_off,
    }
}

pub fn refused(reason: wire::Reason) -> wire::Refused {
    wire::Refused {
        reason: reason as i32,
        ..wire::Refused::default()
    }
}

pub fn row(name: &str, role: &str, kind: wire::StateKind) -> wire::SeatRow {
    wire::SeatRow {
        name: name.into(),
        role: role.into(),
        state: Some(wire::State {
            kind: kind as i32,
            ..wire::State::default()
        }),
        orchestrator: String::new(),
        title: String::new(),
    }
}

pub fn stamp(seconds: i64) -> Option<prost_types::Timestamp> {
    Some(prost_types::Timestamp { seconds, nanos: 0 })
}

impl Desk for Script {
    fn open_seat(
        &self,
        request: wire::OpenSeatRequest,
    ) -> BoxFuture<'_, Result<wire::OpenSeatAnswer, CliError>> {
        let one_off = if request.one_off {
            format!(" one-off text={}", request.text)
        } else {
            String::new()
        };
        self.note(format!(
            "open_seat id={} role={} title={} dir={}{one_off}",
            request.call_id, request.role, request.title, request.directory
        ));
        let answer = self.open.lock().unwrap().clone().unwrap_or_else(|| {
            wire::open_seat_answer::Answer::Started(started(
                "amber-quiet-heron",
                &request.role,
                false,
            ))
        });
        Box::pin(async move {
            Ok(wire::OpenSeatAnswer {
                answer: Some(answer),
            })
        })
    }

    fn resume_seat(
        &self,
        request: wire::ResumeSeatRequest,
    ) -> BoxFuture<'_, Result<wire::ResumeSeatAnswer, CliError>> {
        self.note(format!(
            "resume_seat id={} seat={}",
            request.call_id, request.seat
        ));
        let answer = self.resume.lock().unwrap().clone().unwrap_or_else(|| {
            wire::resume_seat_answer::Answer::Started(started(&request.seat, "developer", false))
        });
        Box::pin(async move {
            Ok(wire::ResumeSeatAnswer {
                answer: Some(answer),
            })
        })
    }

    fn send_to_seat(
        &self,
        request: wire::SendRequest,
    ) -> BoxFuture<'_, Result<wire::SendAnswer, CliError>> {
        self.note(format!(
            "send id={} seat={} way={} text={}",
            request.call_id, request.seat, request.way, request.text
        ));
        let answer = self.sent.lock().unwrap().clone().unwrap_or_else(|| {
            wire::send_answer::Answer::Sent(wire::send_answer::Sent {
                message_id: request.call_id.clone(),
                resumed: false,
            })
        });
        Box::pin(async move {
            Ok(wire::SendAnswer {
                answer: Some(answer),
            })
        })
    }

    fn stop_seat(
        &self,
        request: wire::StopSeatRequest,
    ) -> BoxFuture<'_, Result<wire::StopSeatAnswer, CliError>> {
        self.note(format!("stop id={} seat={}", request.call_id, request.seat));
        Box::pin(async move {
            Ok(wire::StopSeatAnswer {
                answer: Some(wire::stop_seat_answer::Answer::Asked(
                    wire::stop_seat_answer::Asked {
                        seat: request.seat,
                        had_run: !*self.no_run.lock().unwrap(),
                    },
                )),
            })
        })
    }

    fn clear_seat(
        &self,
        request: wire::ClearSeatRequest,
    ) -> BoxFuture<'_, Result<wire::ClearSeatAnswer, CliError>> {
        self.note(format!(
            "clear id={} seat={}",
            request.call_id, request.seat
        ));
        Box::pin(async move {
            Ok(wire::ClearSeatAnswer {
                answer: Some(wire::clear_seat_answer::Answer::Asked(
                    wire::clear_seat_answer::Asked {
                        seat: request.seat,
                        had_run: !*self.no_run.lock().unwrap(),
                        waits: false,
                    },
                )),
            })
        })
    }

    fn retitle_seat(
        &self,
        request: wire::RetitleSeatRequest,
    ) -> BoxFuture<'_, Result<wire::RetitleSeatAnswer, CliError>> {
        self.note(format!(
            "retitle id={} seat={} title={}",
            request.call_id, request.seat, request.title
        ));
        Box::pin(async move {
            Ok(wire::RetitleSeatAnswer {
                answer: Some(wire::retitle_seat_answer::Answer::Done(
                    wire::retitle_seat_answer::Done {
                        seat: request.seat,
                        set: !request.title.is_empty(),
                        asked: request.title.is_empty(),
                    },
                )),
            })
        })
    }

    fn close_seat(
        &self,
        request: wire::CloseSeatRequest,
    ) -> BoxFuture<'_, Result<wire::CloseSeatAnswer, CliError>> {
        self.note(format!(
            "close id={} seat={}{}",
            request.call_id,
            request.seat,
            if request.with_children {
                " with-children"
            } else {
                ""
            }
        ));
        let answer = self.closed.lock().unwrap().clone().unwrap_or_else(|| {
            wire::close_seat_answer::Answer::Closed(wire::close_seat_answer::Closed {
                seat: request.seat.clone(),
                kept_worktree: String::new(),
                kept_ignored: Vec::new(),
                not_removed: None,
                children: Vec::new(),
            })
        });
        Box::pin(async move {
            Ok(wire::CloseSeatAnswer {
                answer: Some(answer),
            })
        })
    }

    fn list_seats(
        &self,
        _: wire::ListSeatsRequest,
    ) -> BoxFuture<'_, Result<wire::ListSeatsAnswer, CliError>> {
        self.note("list_seats".into());
        let seats = self.seats.lock().unwrap().clone();
        Box::pin(async move { Ok(wire::ListSeatsAnswer { seats }) })
    }

    fn show_seat(
        &self,
        request: wire::ShowSeatRequest,
    ) -> BoxFuture<'_, Result<wire::ShowSeatAnswer, CliError>> {
        self.note(format!("show_seat seat={}", request.seat));
        let answer = match self.shown.lock().unwrap().clone() {
            Some(shown) => wire::show_seat_answer::Answer::Shown(shown),
            None => wire::show_seat_answer::Answer::Refused(wire::Refused {
                seat: request.seat,
                ..refused(wire::Reason::NoSuchSeat)
            }),
        };
        Box::pin(async move {
            Ok(wire::ShowSeatAnswer {
                answer: Some(answer),
            })
        })
    }

    fn transcript(
        &self,
        request: wire::TranscriptRequest,
    ) -> BoxFuture<'_, Result<wire::TranscriptAnswer, CliError>> {
        self.note(format!("transcript seat={}", request.seat));
        let turns = self.turns.lock().unwrap().clone();
        let behind = *self.behind.lock().unwrap();
        Box::pin(async move {
            Ok(wire::TranscriptAnswer {
                answer: Some(wire::transcript_answer::Answer::Transcribed(
                    wire::transcript_answer::Transcribed { turns, behind },
                )),
            })
        })
    }

    fn watch_seat(
        &self,
        request: wire::WatchRequest,
    ) -> BoxFuture<'_, Result<wire::WatchAnswer, CliError>> {
        let cursor = request.cursor.unwrap_or_default();
        self.note(format!(
            "watch seat={} begun={} after={} run={} turn={} offset={}",
            request.seat, cursor.begun, cursor.after, cursor.run, cursor.turn, cursor.offset
        ));
        let next = self.watches.lock().unwrap().pop_front();
        Box::pin(async move {
            next.unwrap_or_else(|| {
                Ok(wire::WatchAnswer {
                    answer: Some(wire::watch_answer::Answer::Watched(
                        wire::watch_answer::Watched {
                            items: vec![wire::WatchItem {
                                item: Some(wire::watch_item::Item::Closed(true)),
                            }],
                            cursor: Some(cursor),
                        },
                    )),
                })
            })
        })
    }

    fn wait_stopped(
        &self,
        request: wire::WaitStoppedRequest,
    ) -> BoxFuture<'_, Result<wire::WaitStoppedAnswer, CliError>> {
        self.note(format!("wait_stopped seat={}", request.seat));
        let over = !*self.not_over.lock().unwrap();
        Box::pin(async move {
            Ok(wire::WaitStoppedAnswer {
                answer: Some(wire::wait_stopped_answer::Answer::Waited(
                    wire::wait_stopped_answer::Waited { over },
                )),
            })
        })
    }

    fn list_inbox(
        &self,
        _: wire::ListInboxRequest,
    ) -> BoxFuture<'_, Result<wire::ListInboxAnswer, CliError>> {
        self.note("list_inbox".into());
        let entries = self.entries.lock().unwrap().clone();
        Box::pin(async move { Ok(wire::ListInboxAnswer { entries }) })
    }

    fn show_entry(
        &self,
        request: wire::ShowEntryRequest,
    ) -> BoxFuture<'_, Result<wire::ShowEntryAnswer, CliError>> {
        self.note(format!("show_entry name={}", request.name));
        let answer = self.entry_shown.lock().unwrap().clone();
        Box::pin(async move { Ok(wire::ShowEntryAnswer { answer }) })
    }

    fn answer_entry(
        &self,
        request: wire::AnswerEntryRequest,
    ) -> BoxFuture<'_, Result<wire::EntryAnswer, CliError>> {
        self.note(format!(
            "answer_entry id={} name={} answer={}",
            request.call_id, request.name, request.answer
        ));
        Box::pin(std::future::ready(Ok(self.entry_answer(&request.name))))
    }

    fn resend_entry(
        &self,
        request: wire::ResendEntryRequest,
    ) -> BoxFuture<'_, Result<wire::EntryAnswer, CliError>> {
        self.note(format!(
            "resend_entry id={} name={}",
            request.call_id, request.name
        ));
        Box::pin(std::future::ready(Ok(self.entry_answer(&request.name))))
    }

    fn dismiss_entry(
        &self,
        request: wire::DismissEntryRequest,
    ) -> BoxFuture<'_, Result<wire::EntryAnswer, CliError>> {
        self.note(format!(
            "dismiss_entry id={} name={}",
            request.call_id, request.name
        ));
        Box::pin(std::future::ready(Ok(self.entry_answer(&request.name))))
    }

    fn stop_daemon(
        &self,
        request: wire::StopDaemonRequest,
    ) -> BoxFuture<'_, Result<wire::StopDaemonAnswer, CliError>> {
        self.note(format!(
            "stop_daemon id={} with_agents={}",
            request.call_id, request.with_agents
        ));
        let stopped = self.stopped.lock().unwrap().unwrap_or_default();
        Box::pin(async move {
            Ok(wire::StopDaemonAnswer {
                answer: Some(wire::stop_daemon_answer::Answer::Stopped(stopped)),
            })
        })
    }

    fn show_settings(
        &self,
        _: wire::ShowSettingsRequest,
    ) -> BoxFuture<'_, Result<wire::ShowSettingsAnswer, CliError>> {
        self.note("show_settings".into());
        let settings = self.settings.lock().unwrap().clone();
        let refused = self.settings_refused.lock().unwrap().clone();
        Box::pin(async move {
            Ok(wire::ShowSettingsAnswer {
                answer: Some(match refused {
                    Some(refused) => wire::show_settings_answer::Answer::Refused(refused),
                    None => wire::show_settings_answer::Answer::Settings(
                        wire::show_settings_answer::Settings { settings },
                    ),
                }),
            })
        })
    }
}

impl Script {
    fn entry_answer(&self, name: &str) -> wire::EntryAnswer {
        let answer = self.entry.lock().unwrap().clone().unwrap_or_else(|| {
            wire::entry_answer::Answer::Done(wire::entry_answer::Done {
                name: name.to_owned(),
                waits: false,
                late: false,
            })
        });
        wire::EntryAnswer {
            answer: Some(answer),
        }
    }
}
