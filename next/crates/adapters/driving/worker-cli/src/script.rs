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
    pub workers: Mutex<Vec<wire::WorkerRow>>,
    pub entries: Mutex<Vec<wire::Entry>>,
    pub open: Mutex<Option<wire::open_worker_answer::Answer>>,
    /// What opening a session of the new core is answered: opened, by default.
    pub opened: Mutex<Option<sessions::open_session_answer::Answer>>,
    /// The row of a session whose start was refused, once the daemon says so; none while it does not.
    pub refused_row: Mutex<Option<sessions::SessionRow>>,
    pub resume: Mutex<Option<wire::resume_worker_answer::Answer>>,
    /// What running a worker of the new core is answered: started, by default.
    pub own: Mutex<Option<workers::worker_answer::Answer>>,
    /// The workers of the new core, as its list says them; its door answers a resume only when `own_resume` is set.
    pub lines: Mutex<Vec<workers::WorkerLine>>,
    pub own_resume: Mutex<Option<workers::worker_answer::Answer>>,
    pub shown: Mutex<Option<wire::show_worker_answer::Shown>>,
    pub turns: Mutex<Vec<wire::Turn>>,
    /// The transcript is answered as not whole.
    pub behind: Mutex<bool>,
    pub sent: Mutex<Option<wire::send_answer::Answer>>,
    pub not_over: Mutex<bool>,
    /// What a watch is answered, one for each call, oldest first; when none is left the worker is closed. The cursors that were asked with
    /// are noted in the log.
    pub watches: Mutex<std::collections::VecDeque<Result<wire::WatchAnswer, CliError>>>,
    /// The worker answers a stop that it had no run to stop.
    pub no_run: Mutex<bool>,
    pub closed: Mutex<Option<wire::close_worker_answer::Answer>>,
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

pub fn order(worker: &str, role: &str) -> wire::TerminalOrder {
    wire::TerminalOrder {
        worker: worker.into(),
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

pub fn started(worker: &str, role: &str, prompts_off: bool) -> wire::Started {
    wire::Started {
        worker: worker.into(),
        run: "run-1".into(),
        order: Some(order(worker, role)),
        prompts_off,
        notes: Vec::new(),
    }
}

pub fn refused(reason: wire::Reason) -> wire::Refused {
    wire::Refused {
        reason: reason as i32,
        ..wire::Refused::default()
    }
}

pub fn row(name: &str, role: &str, kind: wire::StateKind) -> wire::WorkerRow {
    wire::WorkerRow {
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
    fn open_worker(
        &self,
        request: wire::OpenWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::OpenWorkerAnswer, CliError>> {
        self.note(format!(
            "open_worker id={} role={} title={} dir={}",
            request.call_id, request.role, request.title, request.directory
        ));
        let answer = self.open.lock().unwrap().clone().unwrap_or_else(|| {
            wire::open_worker_answer::Answer::Started(started(
                "amber-quiet-heron",
                &request.role,
                false,
            ))
        });
        Box::pin(async move {
            Ok(wire::OpenWorkerAnswer {
                answer: Some(answer),
            })
        })
    }

    fn resume_worker(
        &self,
        request: wire::ResumeWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::ResumeWorkerAnswer, CliError>> {
        self.note(format!(
            "resume_worker id={} worker={}",
            request.call_id, request.worker
        ));
        let answer = self.resume.lock().unwrap().clone().unwrap_or_else(|| {
            wire::resume_worker_answer::Answer::Started(started(
                &request.worker,
                "developer",
                false,
            ))
        });
        Box::pin(async move {
            Ok(wire::ResumeWorkerAnswer {
                answer: Some(answer),
            })
        })
    }

    fn send_to_worker(
        &self,
        request: wire::SendRequest,
    ) -> BoxFuture<'_, Result<wire::SendAnswer, CliError>> {
        self.note(format!(
            "send id={} worker={} way={} text={}",
            request.call_id, request.worker, request.way, request.text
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

    fn stop_worker(
        &self,
        request: wire::StopWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::StopWorkerAnswer, CliError>> {
        self.note(format!(
            "stop id={} worker={}",
            request.call_id, request.worker
        ));
        Box::pin(async move {
            Ok(wire::StopWorkerAnswer {
                answer: Some(wire::stop_worker_answer::Answer::Asked(
                    wire::stop_worker_answer::Asked {
                        worker: request.worker,
                        had_run: !*self.no_run.lock().unwrap(),
                    },
                )),
            })
        })
    }

    fn clear_worker(
        &self,
        request: wire::ClearWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::ClearWorkerAnswer, CliError>> {
        self.note(format!(
            "clear id={} worker={}",
            request.call_id, request.worker
        ));
        Box::pin(async move {
            Ok(wire::ClearWorkerAnswer {
                answer: Some(wire::clear_worker_answer::Answer::Asked(
                    wire::clear_worker_answer::Asked {
                        worker: request.worker,
                        had_run: !*self.no_run.lock().unwrap(),
                        waits: false,
                    },
                )),
            })
        })
    }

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

    fn close_worker(
        &self,
        request: wire::CloseWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::CloseWorkerAnswer, CliError>> {
        self.note(format!(
            "close id={} worker={}{}",
            request.call_id,
            request.worker,
            if request.with_children {
                " with-children"
            } else {
                ""
            }
        ));
        let answer = self.closed.lock().unwrap().clone().unwrap_or_else(|| {
            wire::close_worker_answer::Answer::Closed(wire::close_worker_answer::Closed {
                worker: request.worker.clone(),
                kept_worktree: String::new(),
                kept_ignored: Vec::new(),
                not_removed: None,
                children: Vec::new(),
            })
        });
        Box::pin(async move {
            Ok(wire::CloseWorkerAnswer {
                answer: Some(answer),
            })
        })
    }

    fn list_workers(
        &self,
        _: wire::ListWorkersRequest,
    ) -> BoxFuture<'_, Result<wire::ListWorkersAnswer, CliError>> {
        self.note("list_workers".into());
        let workers = self.workers.lock().unwrap().clone();
        Box::pin(async move { Ok(wire::ListWorkersAnswer { workers }) })
    }

    fn show_worker(
        &self,
        request: wire::ShowWorkerRequest,
    ) -> BoxFuture<'_, Result<wire::ShowWorkerAnswer, CliError>> {
        self.note(format!("show_worker worker={}", request.worker));
        let answer = match self.shown.lock().unwrap().clone() {
            Some(shown) => wire::show_worker_answer::Answer::Shown(shown),
            None => wire::show_worker_answer::Answer::Refused(wire::Refused {
                worker: request.worker,
                ..refused(wire::Reason::NoSuchWorker)
            }),
        };
        Box::pin(async move {
            Ok(wire::ShowWorkerAnswer {
                answer: Some(answer),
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

    fn wait_stopped(
        &self,
        request: wire::WaitStoppedRequest,
    ) -> BoxFuture<'_, Result<wire::WaitStoppedAnswer, CliError>> {
        self.note(format!("wait_stopped worker={}", request.worker));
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
