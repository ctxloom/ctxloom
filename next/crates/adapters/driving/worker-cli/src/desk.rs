//! The person's calls on the daemon, as the commands make them: one trait, so that a test passes a scripted daemon, and the real
//! one over the person's service. A call that changes something carries an id made once by the command and kept while the
//! call is repeated, so that repeating it changes nothing twice.

use std::future::Future;
use std::time::Duration;

use door_proto::person::v1 as wire;
use door_proto::person::v1::person_door_client::PersonDoorClient;
use door_proto::sessiondoor::v1 as sessions;
use door_proto::sessiondoor::v1::session_door_client::SessionDoorClient;
use door_proto::workerdoor::v1 as workers;
use door_proto::workerdoor::v1::worker_door_client::WorkerDoorClient;
use door_proto::MAX_MESSAGE;
use futures::future::BoxFuture;
use local_dial::BearerInterceptor;
use local_record::{Keepalive, Record};
use tonic::codegen::InterceptedService;
use tonic::transport::Channel;
use tonic::{Code, Status};

use crate::error::CliError;

macro_rules! desk {
    ($($method:ident($request:ident) -> $answer:ident;)*) => {
        /// The daemon's person service, call by call.
        pub trait Desk: Send + Sync {
            $(fn $method(&self, request: wire::$request) -> BoxFuture<'_, Result<wire::$answer, CliError>>;)*
        }

        impl Desk for GrpcDesk {
            $(fn $method(&self, request: wire::$request) -> BoxFuture<'_, Result<wire::$answer, CliError>> {
                Box::pin(async move {
                    self.repeating(|mut client| {
                        let request = request.clone();
                        async move { client.$method(request).await.map(tonic::Response::into_inner) }
                    })
                    .await
                })
            })*
        }
    };
}

desk! {
    open_worker(OpenWorkerRequest) -> OpenWorkerAnswer;
    resume_worker(ResumeWorkerRequest) -> ResumeWorkerAnswer;
    send_to_worker(SendRequest) -> SendAnswer;
    stop_worker(StopWorkerRequest) -> StopWorkerAnswer;
    clear_worker(ClearWorkerRequest) -> ClearWorkerAnswer;
    retitle_worker(RetitleWorkerRequest) -> RetitleWorkerAnswer;
    close_worker(CloseWorkerRequest) -> CloseWorkerAnswer;
    list_workers(ListWorkersRequest) -> ListWorkersAnswer;
    show_worker(ShowWorkerRequest) -> ShowWorkerAnswer;
    transcript(TranscriptRequest) -> TranscriptAnswer;
    watch_worker(WatchRequest) -> WatchAnswer;
    wait_stopped(WaitStoppedRequest) -> WaitStoppedAnswer;
    list_inbox(ListInboxRequest) -> ListInboxAnswer;
    show_entry(ShowEntryRequest) -> ShowEntryAnswer;
    answer_entry(AnswerEntryRequest) -> EntryAnswer;
    resend_entry(ResendEntryRequest) -> EntryAnswer;
    dismiss_entry(DismissEntryRequest) -> EntryAnswer;
    stop_daemon(StopDaemonRequest) -> StopDaemonAnswer;
    show_settings(ShowSettingsRequest) -> ShowSettingsAnswer;
    observe_library(ObserveLibraryRequest) -> ObserveLibraryAnswer;
    record_library_change(RecordLibraryChangeRequest) -> RecordLibraryChangeAnswer;
}

fn no_door<T: Send + 'static>(call: &str) -> BoxFuture<'static, Result<T, CliError>> {
    let call = call.to_owned();
    Box::pin(async move { Err(CliError::EmptyAnswer { call }) })
}

/// The calls of the workers' door, each made as the person's calls are: a connection of its own for each try, the same request.
macro_rules! door_calls {
    ($($name:ident($method:ident: $request:ident) -> $answer:ident;)*) => {
        $(fn $name(
            &self,
            request: workers::$request,
        ) -> BoxFuture<'_, Result<workers::$answer, CliError>> {
            Box::pin(async move {
                self.repeating_as(
                    |desk| Box::pin(desk.connect_workers()),
                    |mut client| {
                        let request = request.clone();
                        async move {
                            client.$method(request).await.map(tonic::Response::into_inner)
                        }
                    },
                )
                .await
            })
        })*
    };
}

/// The person's calls for the sessions of the new core.
pub trait SessionDesk: Send + Sync {
    fn open_session(
        &self,
        request: sessions::OpenSessionRequest,
    ) -> BoxFuture<'_, Result<sessions::OpenSessionAnswer, CliError>>;

    /// `ctxloom run ROLE`: the worker is opened and resumed in one call.
    fn door_run(
        &self,
        _request: workers::RunWorkerRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("run_worker")
    }

    /// The other commands on a worker of the new core, and its list and its show. A desk that has no such door says so, and the command
    /// goes the old way.
    fn door_resume(
        &self,
        _request: workers::ResumeWorkerRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("resume_worker")
    }

    fn door_send(
        &self,
        _request: workers::SendRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("send_to_worker")
    }

    fn door_stop(
        &self,
        _request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("stop_worker")
    }

    fn door_clear(
        &self,
        _request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("clear_worker")
    }

    fn door_close(
        &self,
        _request: workers::CloseRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("close_worker")
    }

    /// The record of the worker's damaged run is set aside, and the worker is free of the damage when this is answered.
    fn door_set_aside(
        &self,
        _request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
        no_door("set_store_aside")
    }

    fn door_list(
        &self,
        _request: workers::ListWorkersRequest,
    ) -> BoxFuture<'_, Result<workers::ListWorkersAnswer, CliError>> {
        no_door("list_workers")
    }

    fn door_show(
        &self,
        _request: workers::NamedRequest,
    ) -> BoxFuture<'_, Result<workers::ShowWorkerAnswer, CliError>> {
        no_door("show_worker")
    }

    /// Comes with the row of the session when its start is refused, and never otherwise: a session whose rows end for another reason, or
    /// that cannot be followed, is not one that was refused. What a command that waits for its run waits beside.
    fn refused_start(&self, session: String) -> BoxFuture<'_, sessions::SessionRow>;
}

/// Whether the row says that the session has come to its end without a run that could answer: its start was refused, or it ended with no
/// run (the start was not made, or no runner came in its time). Whoever waits for a run waits for no more.
pub fn ends_without_a_run(row: &sessions::SessionRow) -> bool {
    row.state == "refused" || (row.state == "ended" && row.run.is_empty())
}

/// How long the follow of a session waits before it asks again when the daemon is away or its rows ended before a final one.
const FOLLOW_AGAIN: Duration = Duration::from_secs(1);

/// The calls that start a run for her own command: the answer is the call's first message, and the call is kept open (in the desk,
/// which lives as long as her command) until the daemon ends it, which it does when it sees the run's lock taken. A command that dies
/// before that breaks the call, and that is how the daemon knows the start is over.
macro_rules! door_held {
    ($($name:ident($method:ident: $request:ident);)*) => {
        $(fn $name(
            &self,
            request: workers::$request,
        ) -> BoxFuture<'_, Result<workers::WorkerAnswer, CliError>> {
            Box::pin(async move {
                self.repeating_as(
                    |desk| Box::pin(desk.connect_workers()),
                    |mut client| {
                        let request = request.clone();
                        async move {
                            let mut call = client.$method(request).await?.into_inner();
                            // What the daemon says while the call waits comes before the answer, and is said at once.
                            let first = loop {
                                let message = call.message().await?.ok_or_else(|| {
                                    Status::unavailable("the call ended without an answer")
                                })?;
                                match message.answer {
                                    Some(workers::worker_answer::Answer::Said(note)) => {
                                        eprintln!("note: {}", crate::plain::line(&note));
                                    }
                                    _ => break message,
                                }
                            };
                            self.holds
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(call);
                            Ok(first)
                        }
                    },
                )
                .await
            })
        })*
    };
}

impl SessionDesk for GrpcDesk {
    door_held! {
        door_run(run_worker: RunWorkerRequest);
        door_resume(resume_worker: ResumeWorkerRequest);
    }

    door_calls! {
        door_send(send_to_worker: SendRequest) -> WorkerAnswer;
        door_stop(stop_worker: NamedRequest) -> WorkerAnswer;
        door_clear(clear_worker: NamedRequest) -> WorkerAnswer;
        door_close(close_worker: CloseRequest) -> WorkerAnswer;
        door_set_aside(set_store_aside: NamedRequest) -> WorkerAnswer;
        door_list(list_workers: ListWorkersRequest) -> ListWorkersAnswer;
        door_show(show_worker: NamedRequest) -> ShowWorkerAnswer;
    }

    fn refused_start(&self, session: String) -> BoxFuture<'_, sessions::SessionRow> {
        Box::pin(async move {
            // Followed until a row that is final, however long the daemon is away: no count of tries, since a daemon that comes back may
            // refuse the start. A session that ended with no run is an end too, with its reason.
            loop {
                let row = self
                    .follow_session_until_once(&session, ends_without_a_run)
                    .await;
                if let Some(row) = row.filter(ends_without_a_run) {
                    return row;
                }
                self.pause(FOLLOW_AGAIN).await;
                self.renew();
            }
        })
    }

    fn open_session(
        &self,
        request: sessions::OpenSessionRequest,
    ) -> BoxFuture<'_, Result<sessions::OpenSessionAnswer, CliError>> {
        Box::pin(async move {
            self.repeating_as(
                |desk| Box::pin(desk.connect_sessions()),
                |mut client| {
                    let request = request.clone();
                    async move {
                        client
                            .open_session(request)
                            .await
                            .map(tonic::Response::into_inner)
                    }
                },
            )
            .await
        })
    }
}

impl GrpcDesk {
    /// One following of the session's rows: the row that `wanted` asks for, or the last one if the rows end; none if the daemon cannot
    /// be reached or the rows broke.
    async fn follow_session_until_once(
        &self,
        session: &str,
        wanted: impl Fn(&sessions::SessionRow) -> bool,
    ) -> Option<sessions::SessionRow> {
        let mut client = self.connect_sessions().await.ok()?;
        let mut rows = client
            .follow_session(sessions::FollowSessionRequest {
                session: session.to_owned(),
            })
            .await
            .ok()?
            .into_inner();
        let mut seen = None;
        while let Ok(Some(row)) = rows.message().await {
            let done = wanted(&row);
            seen = Some(row);
            if done {
                break;
            }
        }
        seen
    }

    /// The rows of the session's entry in the list, as the daemon sends them, until one of them is what `wanted` asks for (or the daemon
    /// ends them: the session has ended or its start was refused). That row, or the last one. A daemon that is away or ended while the
    /// rows come is followed again as a call is repeated: the rows are states, so seeing one twice changes nothing.
    pub async fn follow_session_until(
        &self,
        session: &str,
        wanted: impl Fn(&sessions::SessionRow) -> bool,
    ) -> Result<Option<sessions::SessionRow>, CliError> {
        let mut last = String::new();
        for attempt in 1..=self.patience.attempts {
            if attempt > 1 {
                tokio::time::sleep(self.patience.pause * (attempt - 1)).await;
                self.renew();
            }
            let mut client = match self.connect_sessions().await {
                Ok(client) => client,
                Err(why) => {
                    last = why;
                    continue;
                }
            };
            let followed = client
                .follow_session(sessions::FollowSessionRequest {
                    session: session.to_owned(),
                })
                .await;
            let mut rows = match followed {
                Ok(rows) => rows.into_inner(),
                Err(status) => {
                    last = status.message().to_owned();
                    continue;
                }
            };
            let mut seen = None;
            loop {
                match rows.message().await {
                    Ok(Some(row)) => {
                        let done = wanted(&row);
                        seen = Some(row);
                        if done {
                            return Ok(seen);
                        }
                    }
                    // The daemon ended the rows: the session is over, or this one went away. A row that was final is the answer.
                    Ok(None) => {
                        if seen.is_some() {
                            return Ok(seen);
                        }
                        break;
                    }
                    // The daemon says that it cannot follow: that is said, and not followed again as a daemon that is away is.
                    Err(status) if status.code() == tonic::Code::Internal => {
                        return Err(CliError::CallFailed {
                            status: "follow".to_owned(),
                            ext_err_txt: status.message().to_owned(),
                        });
                    }
                    Err(status) => {
                        last = status.message().to_owned();
                        break;
                    }
                }
            }
        }
        Err(CliError::CallFailed {
            status: "follow".to_owned(),
            ext_err_txt: last,
        })
    }
}

/// A call id: made once, by the command, for one call.
pub fn new_call_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// How hard the commands try before they say the daemon is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// Calls made at most, the first included.
    pub attempts: u32,
    /// The wait before try `n` (from the second) is `pause * (n - 1)`.
    pub pause: Duration,
    pub connect: Duration,
    /// How long one try may take to be answered. A stop that waits is the longest.
    pub call: Duration,
}

impl Patience {
    /// The longest time that can pass between two of its calls reaching the daemon: the longest pause, and the connection that a try
    /// may wait for before it fails.
    #[must_use]
    pub fn longest_gap(&self) -> Duration {
        self.pause * self.attempts.saturating_sub(1) + self.connect
    }

    /// `[inferred]` A command is a person's, and the daemon is on this machine: tries for as long as the supervisor takes to start a
    /// daemon that was killed (its first wait is five seconds), and then it says so.
    pub const fn commands() -> Self {
        Self {
            attempts: 10,
            pause: Duration::from_millis(1000),
            connect: Duration::from_secs(5),
            call: Duration::from_secs(5 * 60),
        }
    }
}

type Wired = PersonDoorClient<InterceptedService<Channel, BearerInterceptor>>;
type WorkerWired = WorkerDoorClient<InterceptedService<Channel, BearerInterceptor>>;
type SessionWired = SessionDoorClient<InterceptedService<Channel, BearerInterceptor>>;

/// The person's service of the daemon whose record is `record`, called over loopback under the key in the record.
pub struct GrpcDesk {
    record: std::sync::Mutex<Record>,
    /// Where the record of the daemon that serves now is read again: a daemon that was killed and started again is another
    /// server, with another port, certificate and key.
    fresh: Option<Box<dyn Fn() -> Option<Record> + Send + Sync>>,
    patience: Patience,
    /// How the follow of a session pauses between its tries: the clock's own sleep, or a test's.
    pausing: Option<Box<dyn Fn(Duration) -> BoxFuture<'static, ()> + Send + Sync>>,
    /// The calls of a start that stay open until the daemon sees the run's lock taken.
    holds: std::sync::Mutex<Vec<tonic::Streaming<workers::WorkerAnswer>>>,
}

impl GrpcDesk {
    pub fn new(record: Record, patience: Patience) -> Self {
        Self {
            record: std::sync::Mutex::new(record),
            fresh: None,
            patience,
            pausing: None,
            holds: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// The pauses between the tries of a follow are made by `pausing`: a test's clock, which passes at once.
    #[must_use]
    pub fn pausing_with(
        mut self,
        pausing: impl Fn(Duration) -> BoxFuture<'static, ()> + Send + Sync + 'static,
    ) -> Self {
        self.pausing = Some(Box::new(pausing));
        self
    }

    async fn pause(&self, how_long: Duration) {
        match &self.pausing {
            Some(pausing) => pausing(how_long).await,
            None => tokio::time::sleep(how_long).await,
        }
    }

    /// Reads the record again before each try after the first, with `fresh`: a try that follows a lost connection goes to the daemon
    /// that serves by then, which is not the one the command began with when that one was killed.
    #[must_use]
    pub fn renewing(mut self, fresh: impl Fn() -> Option<Record> + Send + Sync + 'static) -> Self {
        self.fresh = Some(Box::new(fresh));
        self
    }

    fn current(&self) -> Record {
        self.record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn renew(&self) {
        if let Some(record) = self.fresh.as_ref().and_then(|fresh| fresh()) {
            *self
                .record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = record;
        }
    }

    async fn connect(&self) -> Result<Wired, String> {
        let (channel, record) = self.channel().await?;
        Ok(
            PersonDoorClient::with_interceptor(channel, BearerInterceptor::new(&record.bearer))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
        )
    }

    async fn channel(&self) -> Result<(Channel, Record), String> {
        let record = self.current();
        let channel = local_dial::pinned_channel(
            &record.endpoint.url(),
            &record.cert,
            self.patience.connect,
            Keepalive::default(),
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok((channel, record))
    }

    async fn connect_workers(&self) -> Result<WorkerWired, String> {
        let (channel, record) = self.channel().await?;
        Ok(
            WorkerDoorClient::with_interceptor(channel, BearerInterceptor::new(&record.bearer))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
        )
    }

    async fn connect_sessions(&self) -> Result<SessionWired, String> {
        let (channel, record) = self.channel().await?;
        Ok(
            SessionDoorClient::with_interceptor(channel, BearerInterceptor::new(&record.bearer))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
        )
    }

    /// Makes the call over a connection of its own for each try. A try whose answer is lost or never comes is followed by
    /// another with the same request, and so the same id.
    async fn repeating<T, F, Fut>(&self, send: F) -> Result<T, CliError>
    where
        F: FnMut(Wired) -> Fut,
        Fut: Future<Output = Result<T, Status>>,
    {
        self.repeating_as(|desk| Box::pin(desk.connect()), send)
            .await
    }

    /// As [`GrpcDesk::repeating`], over the client that `connect` makes.
    async fn repeating_as<C, T, F, Fut>(
        &self,
        connect: impl for<'a> Fn(&'a GrpcDesk) -> BoxFuture<'a, Result<C, String>>,
        mut send: F,
    ) -> Result<T, CliError>
    where
        F: FnMut(C) -> Fut,
        Fut: Future<Output = Result<T, Status>>,
    {
        let mut last = String::new();
        for attempt in 1..=self.patience.attempts {
            if attempt > 1 {
                tokio::time::sleep(self.patience.pause * (attempt - 1)).await;
                self.renew();
            }
            let client = match connect(self).await {
                Ok(client) => client,
                Err(why) => {
                    last = why;
                    continue;
                }
            };
            match tokio::time::timeout(self.patience.call, send(client)).await {
                Err(_) => last = "no answer in time".to_owned(),
                Ok(Ok(answer)) => return Ok(answer),
                Ok(Err(status)) => match status.code() {
                    Code::Unauthenticated | Code::PermissionDenied => {
                        return Err(CliError::KeyRefused)
                    }
                    Code::FailedPrecondition => {
                        return Err(CliError::NoBus {
                            ext_err_txt: status.message().to_owned(),
                        })
                    }
                    Code::Unavailable
                    | Code::DeadlineExceeded
                    | Code::Cancelled
                    | Code::Aborted
                    | Code::Unknown => last = format!("{}: {}", status.code(), status.message()),
                    code => {
                        return Err(CliError::CallFailed {
                            status: code.to_string(),
                            ext_err_txt: status.message().to_owned(),
                        })
                    }
                },
            }
        }
        Err(CliError::DaemonGone {
            attempts: self.patience.attempts,
            ext_err_txt: last,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(state: &str, run: &str) -> sessions::SessionRow {
        sessions::SessionRow {
            state: state.to_owned(),
            run: run.to_owned(),
            ..sessions::SessionRow::default()
        }
    }

    #[test]
    fn a_refused_start_and_a_session_that_ended_with_no_run_are_ends_and_nothing_else_is() {
        assert!(ends_without_a_run(&row("refused", "")));
        assert!(ends_without_a_run(&row("ended", "")));
        assert!(!ends_without_a_run(&row("ended", "call-1.1")));
        assert!(!ends_without_a_run(&row("starting", "")));
        assert!(!ends_without_a_run(&row("opened", "")));
    }
}
