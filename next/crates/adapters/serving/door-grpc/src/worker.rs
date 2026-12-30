//! The person's service for the workers of the new core, over the daemon's keeper of them. It judges nothing of who calls: a call that got
//! here carried the person's key.

use std::path::PathBuf;
use std::sync::Arc;

use door_proto::workerdoor::v1 as wire;
use door_proto::workerdoor::v1::worker_door_server::{WorkerDoor, WorkerDoorServer};
use tonic::{Request, Response, Status};
use worker_ports::{CallId, WorkerCall, WorkerFailure, WorkerKeeper, WorkerRefusal};

use crate::error::BadCall;

/// The service, made to be added to the person's server.
pub fn worker_door(keeper: Arc<dyn WorkerKeeper>) -> WorkerDoorServer<WorkerService> {
    WorkerDoorServer::new(WorkerService { keeper })
        .max_decoding_message_size(door_proto::MAX_MESSAGE)
        .max_encoding_message_size(door_proto::MAX_MESSAGE)
}

pub struct WorkerService {
    keeper: Arc<dyn WorkerKeeper>,
}

fn required(value: String, field: &'static str) -> Result<String, BadCall> {
    if value.is_empty() {
        Err(BadCall::MissingField { field })
    } else {
        Ok(value)
    }
}

fn line_of(l: worker_ports::WorkerLine) -> wire::WorkerLine {
    wire::WorkerLine {
        name: l.name,
        role: l.role,
        state: l.state,
        since: l.since,
        spawner: l.spawner,
        title: l.title,
    }
}

fn refused_of(r: WorkerRefusal) -> wire::Refused {
    wire::Refused {
        code: r.code,
        advice: r.advice,
        worker: r.worker,
        names: r.names,
        since: r.since,
        place: r.place,
        detail: r.detail,
    }
}

impl WorkerService {
    async fn ask(
        &self,
        call: String,
        what: WorkerCall,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        use wire::worker_answer::Answer;
        if call.is_empty() {
            return Err(BadCall::MissingCallId.into());
        }
        let answer = match self.keeper.call(CallId::from(call), what).await {
            Ok(done) => {
                let (session, run, record, notes) = done.run.map_or_else(Default::default, |p| {
                    (p.session, p.run, p.record.display().to_string(), p.notes)
                });
                Answer::Done(wire::Done {
                    worker: done.worker,
                    recorded: done.recorded,
                    session,
                    run,
                    record,
                    notes,
                    had_run: done.had_run,
                    over: done.over,
                })
            }
            Err(WorkerFailure::Refused(r)) => Answer::Refused(wire::Refused {
                code: r.code,
                advice: r.advice,
                worker: r.worker,
                names: r.names,
                since: r.since,
                place: r.place,
                detail: r.detail,
            }),
            Err(WorkerFailure::Unavailable { why }) => return Err(Status::unavailable(why)),
        };
        Ok(Response::new(wire::WorkerAnswer {
            answer: Some(answer),
        }))
    }
}

#[tonic::async_trait]
impl WorkerDoor for WorkerService {
    async fn list_workers(
        &self,
        _: Request<wire::ListWorkersRequest>,
    ) -> Result<Response<wire::ListWorkersAnswer>, Status> {
        let done = match self
            .keeper
            .call(CallId::from("list".to_owned()), WorkerCall::List)
            .await
        {
            Ok(done) => done,
            Err(WorkerFailure::Refused(r)) => return Err(Status::internal(r.code)),
            Err(WorkerFailure::Unavailable { why }) => return Err(Status::unavailable(why)),
        };
        Ok(Response::new(wire::ListWorkersAnswer {
            workers: done.lines.into_iter().map(line_of).collect(),
        }))
    }

    async fn show_worker(
        &self,
        request: Request<wire::NamedRequest>,
    ) -> Result<Response<wire::ShowWorkerAnswer>, Status> {
        use wire::show_worker_answer::Answer;
        let worker = required(request.into_inner().worker, "worker")?;
        let answer = match self
            .keeper
            .call(CallId::from("show".to_owned()), WorkerCall::Show { worker })
            .await
        {
            Ok(done) => match done.shown {
                Some(s) => Answer::Shown(wire::Shown {
                    line: Some(line_of(s.line)),
                    runs: s
                        .runs
                        .into_iter()
                        .map(|r| wire::RunLine {
                            number: r.number,
                            since: r.since,
                            until: r.until,
                            how: r.how,
                            code: r.code,
                            signal: r.signal,
                        })
                        .collect(),
                    folder: s.folder,
                    children: s.children,
                }),
                None => return Err(Status::internal("no worker shown")),
            },
            Err(WorkerFailure::Refused(r)) => Answer::Refused(refused_of(r)),
            Err(WorkerFailure::Unavailable { why }) => return Err(Status::unavailable(why)),
        };
        Ok(Response::new(wire::ShowWorkerAnswer {
            answer: Some(answer),
        }))
    }

    async fn run_worker(
        &self,
        request: Request<wire::RunWorkerRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Run {
            role: required(r.role, "role")?,
            title: r.title,
            directory: PathBuf::from(required(r.directory, "directory")?),
            may_miss: r.may_miss,
        };
        self.ask(r.call_id, what).await
    }

    async fn open_worker(
        &self,
        request: Request<wire::OpenWorkerRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Open {
            role: required(r.role, "role")?,
            title: r.title,
            directory: PathBuf::from(required(r.directory, "directory")?),
            may_miss: r.may_miss,
        };
        self.ask(r.call_id, what).await
    }

    async fn resume_worker(
        &self,
        request: Request<wire::ResumeWorkerRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Resume {
            worker: required(r.worker, "worker")?,
            may_miss: r.may_miss,
        };
        self.ask(r.call_id, what).await
    }

    async fn send_to_worker(
        &self,
        request: Request<wire::SendRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Send {
            worker: required(r.worker, "worker")?,
            text: required(r.text, "text")?,
            way: r.way,
        };
        self.ask(r.call_id, what).await
    }

    async fn stop_worker(
        &self,
        request: Request<wire::NamedRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Stop {
            worker: required(r.worker, "worker")?,
        };
        self.ask(r.call_id, what).await
    }

    async fn clear_worker(
        &self,
        request: Request<wire::NamedRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Clear {
            worker: required(r.worker, "worker")?,
        };
        self.ask(r.call_id, what).await
    }

    async fn close_worker(
        &self,
        request: Request<wire::CloseRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::Close {
            worker: required(r.worker, "worker")?,
            with_children: r.with_children,
        };
        self.ask(r.call_id, what).await
    }

    async fn set_store_aside(
        &self,
        request: Request<wire::NamedRequest>,
    ) -> Result<Response<wire::WorkerAnswer>, Status> {
        let r = request.into_inner();
        let what = WorkerCall::SetStoreAside {
            worker: required(r.worker, "worker")?,
        };
        self.ask(r.call_id, what).await
    }
}
