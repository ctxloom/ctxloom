//! A scripted daemon for the tests: it logs each call, and answers what it was given to answer.

use std::sync::Mutex;

use door_proto::person::v1 as wire;
use door_proto::sessiondoor::v1 as sessions;
use door_proto::workerdoor::v1 as workers;
use futures::future::BoxFuture;

use crate::desk::{Desk, SessionDesk};
use crate::error::CliError;

#[derive(Default)]
pub struct Script {
    pub log: Mutex<Vec<String>>,
    pub entries: Mutex<Vec<wire::Entry>>,
    /// What opening a session of the new core is answered: opened, by default.
    pub opened: Mutex<Option<sessions::open_session_answer::Answer>>,
    /// The row of a session whose start was refused, once the daemon says so; none while it does not.
    pub refused_row: Mutex<Option<sessions::SessionRow>>,
    /// What running a worker of the new core is answered: started, by default.
    pub own: Mutex<Option<workers::worker_answer::Answer>>,
    /// The workers of the new core, as its list says them; its door answers a resume only when `own_resume` is set.
    pub lines: Mutex<Vec<workers::WorkerLine>>,
    pub own_resume: Mutex<Option<workers::worker_answer::Answer>>,
    /// What a send, a stop, a clear or a close of a worker of the new core is answered: done, with a run that is over, by default.
    pub done: Mutex<Option<workers::worker_answer::Answer>>,
    /// What showing a worker of the new core is answered.
    pub shown: Mutex<Option<workers::Shown>>,
    pub turns: Mutex<Vec<wire::Turn>>,
    /// The transcript is answered as not whole.
    pub behind: Mutex<bool>,
    /// What a watch is answered, one for each call, oldest first; when none is left the worker is closed. The cursors that were asked with
    /// are noted in the log.
    pub watches: Mutex<std::collections::VecDeque<Result<wire::WatchAnswer, CliError>>>,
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

pub fn refused(reason: wire::Reason) -> wire::Refused {
    wire::Refused {
        reason: reason as i32,
        ..wire::Refused::default()
    }
}

pub fn stamp(seconds: i64) -> Option<prost_types::Timestamp> {
    Some(prost_types::Timestamp { seconds, nanos: 0 })
}

impl Desk for Script {
    fn retitle_worker(
        &self,
        request: wire::RetitleWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::RetitleWorkerAnswer, CliError>> {
        self.note(format!(
            "retitle id={} worker={} title={}",
            request.call_id, request.worker, request.title
        ));
        Box::pin(async move {
            Ok(wire::RetitleWorkerAnswer {
                answer: Some(wire::retitle_worker_answer::Answer::Done(
                    wire::retitle_worker_answer::Done {
                        worker: request.worker,
                        set: !request.title.is_empty(),
                        asked: request.title.is_empty(),
                    },
                )),
            })
        })
    }

    fn transcript(
        &self,
        request: wire::TranscriptRequest,
    ) -> BoxFuture<'_, Result<wire::TranscriptAnswer, CliError>> {
        self.note(format!("transcript worker={}", request.worker));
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

    fn watch_worker(
        &self,
        request: wire::WatchRequest,
    ) -> BoxFuture<'_, Result<wire::WatchAnswer, CliError>> {
        let cursor = request.cursor.unwrap_or_default();
        self.note(format!(
            "watch worker={} begun={} after={} run={} turn={} offset={}",
            request.worker, cursor.begun, cursor.after, cursor.run, cursor.turn, cursor.offset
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

    fn observe_library(
        &self,
        request: wire::ObserveLibraryRequest,
    ) -> BoxFuture<'_, Result<wire::ObserveLibraryAnswer, CliError>> {
        self.note(format!(
            "observe_library id={} library={} files={}",
            request.call_id,
            request.library,
            request.files.len()
        ));
        Box::pin(async {
            Ok(wire::ObserveLibraryAnswer {
                answer: Some(wire::observe_library_answer::Answer::Done(
                    wire::observe_library_answer::Done { found: 0 },
                )),
            })
        })
    }

    fn record_library_change(
        &self,
        request: wire::RecordLibraryChangeRequest,
    ) -> BoxFuture<'_, Result<wire::RecordLibraryChangeAnswer, CliError>> {
        self.note(format!(
            "record_library_change id={} library={} change={} files={}",
            request.call_id,
            request.library,
            request.change,
            request.files.len()
        ));
        Box::pin(async {
            Ok(wire::RecordLibraryChangeAnswer {
                answer: Some(wire::record_library_change_answer::Answer::Done(
                    wire::record_library_change_answer::Done { recorded: true },
                )),
            })
        })
    }
}

impl Script {
    fn done_answer(&self, worker: &str) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        let answer = self.done.lock().unwrap().clone().unwrap_or_else(|| {
            workers::worker_answer::Answer::Done(workers::Done {
                worker: worker.to_owned(),
                had_run: true,
                over: true,
                ..workers::Done::default()
            })
        });
        Box::pin(async move {
            Ok(workers::WorkerAnswer {
                answer: Some(answer),
            })
        })
    }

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

impl SessionDesk for Script {
    fn door_run(
        &self,
        request: workers::RunWorkerRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!(
            "run_worker id={} role={} title={} dir={}",
            request.call_id, request.role, request.title, request.directory
        ));
        let answer = self.own.lock().unwrap().clone().unwrap_or_else(|| {
            workers::worker_answer::Answer::Done(workers::Done {
                worker: "amber-quiet-heron".to_owned(),
                session: "amber-quiet-heron.1".to_owned(),
                run: "amber-quiet-heron.1.1".to_owned(),
                record: "/data/runners/amber-quiet-heron.1.1.door".to_owned(),
                ..workers::Done::default()
            })
        });
        Box::pin(async move {
            Ok(workers::WorkerAnswer {
                answer: Some(answer),
            })
        })
    }

    fn door_list(
        &self,
        _: workers::ListWorkersRequest,
    ) -> BoxFuture<'_, Result<workers::ListWorkersAnswer, CliError>> {
        let workers = self.lines.lock().unwrap().clone();
        Box::pin(async move { Ok(workers::ListWorkersAnswer { workers }) })
    }

    fn door_resume(
        &self,
        request: workers::ResumeWorkerRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!("door_resume worker={}", request.worker));
        let answer = self.own_resume.lock().unwrap().clone();
        Box::pin(async move {
            match answer {
                Some(answer) => Ok(workers::WorkerAnswer {
                    answer: Some(answer),
                }),
                None => Err(CliError::EmptyAnswer {
                    call: "resume_worker".to_owned(),
                }),
            }
        })
    }

    fn door_send(
        &self,
        request: workers::SendRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!(
            "door_send id={} worker={} way={} text={}",
            request.call_id, request.worker, request.way, request.text
        ));
        self.done_answer(&request.worker)
    }

    fn door_stop(
        &self,
        request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!(
            "door_stop id={} worker={}",
            request.call_id, request.worker
        ));
        self.done_answer(&request.worker)
    }

    fn door_clear(
        &self,
        request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!(
            "door_clear id={} worker={}",
            request.call_id, request.worker
        ));
        self.done_answer(&request.worker)
    }

    fn door_close(
        &self,
        request: workers::CloseRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        self.note(format!(
            "door_close id={} worker={}{}",
            request.call_id,
            request.worker,
            if request.with_children {
                " with-children"
            } else {
                ""
            }
        ));
        self.done_answer(&request.worker)
    }

    fn door_show(
        &self,
        request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::ShowWorkerAnswer, CliError>> {
        self.note(format!("door_show worker={}", request.worker));
        let shown = self.shown.lock().unwrap().clone();
        Box::pin(async move {
            Ok(workers::ShowWorkerAnswer {
                answer: Some(match shown {
                    Some(shown) => workers::show_worker_answer::Answer::Shown(shown),
                    None => workers::show_worker_answer::Answer::Refused(workers::Refused {
                        code: "no-such-worker".into(),
                        worker: request.worker.clone(),
                        ..workers::Refused::default()
                    }),
                }),
            })
        })
    }

    fn open_session(
        &self,
        request: sessions::OpenSessionRequest,
    ) -> BoxFuture<'_, Result<sessions::OpenSessionAnswer, CliError>> {
        self.note(format!(
            "open_session id={} role={} dir={} text={}",
            request.call_id, request.role, request.directory, request.text
        ));
        let answer = self.opened.lock().unwrap().clone().unwrap_or_else(|| {
            sessions::open_session_answer::Answer::Opened(sessions::Opened {
                session: request.call_id.clone(),
                run: format!("{}.1", request.call_id),
                record: format!("/data/runners/{}.1.door", request.call_id),
                notes: Vec::new(),
            })
        });
        Box::pin(async move {
            Ok(sessions::OpenSessionAnswer {
                answer: Some(answer),
            })
        })
    }

    fn refused_start(&self, _: String) -> BoxFuture<'_, sessions::SessionRow> {
        Box::pin(async move {
            let row = self.refused_row.lock().unwrap().clone();
            match row {
                Some(row) => row,
                None => std::future::pending().await,
            }
        })
    }
}
