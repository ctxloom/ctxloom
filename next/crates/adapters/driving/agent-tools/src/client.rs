//! The client of the door: one call, made once, repeated under its call id while its answer is lost.

use std::future::Future;
use std::time::Duration;

use door_proto::agent::v1 as wire;
use door_proto::agent::v1::agent_door_client::AgentDoorClient;
use door_proto::MAX_MESSAGE;
use local_dial::BearerInterceptor;
use local_record::Keepalive;
use tonic::codegen::InterceptedService;
use tonic::transport::Channel;
use tonic::{Code, Status};

use crate::error::ToolsError;
use crate::link::Link;

type Door = AgentDoorClient<InterceptedService<Channel, BearerInterceptor>>;

/// How hard a client tries before it says the runner is gone: a bound on tries and on each wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// Calls made at most, the first included.
    pub attempts: u32,
    /// The wait before try `n` (from the second) is `pause * (n - 1)`.
    pub pause: Duration,
    /// How long a connection may take.
    pub connect: Duration,
    /// How long one try may take to be answered.
    pub call: Duration,
}

impl Patience {
    /// A hook holds up its agent: two tries, about 10 seconds in all, and then it goes on without an answer. Claude Code cancels a hook
    /// at 30 seconds and sends the prompt without it (documented), and a reading of the files that takes over 3 seconds asks nothing.
    /// [inferred]
    pub const fn hook() -> Self {
        Self {
            attempts: 2,
            pause: Duration::from_millis(200),
            connect: Duration::from_secs(1),
            call: Duration::from_secs(4),
        }
    }

    /// One of ctxloom's tools: the daemon behind it may be busy. [inferred]
    pub const fn tool() -> Self {
        Self {
            attempts: 4,
            pause: Duration::from_millis(500),
            connect: Duration::from_secs(5),
            call: Duration::from_secs(5 * 60),
        }
    }

    /// A permission ask waits for a person, to the time that the runner gives it; a try that goes
    /// longer than the runner's own limit is repeated. [inferred]
    pub const fn ask() -> Self {
        Self {
            attempts: 4,
            pause: Duration::from_millis(500),
            connect: Duration::from_secs(5),
            call: Duration::from_secs(31 * 60),
        }
    }
}

/// The calls of the agent's service, each made once and repeated under one call id.
#[derive(Clone, Debug)]
pub struct DoorClient {
    link: Link,
    patience: Patience,
}

/// What a failed try was: told only by the status and never by its text.
enum Lost {
    /// The answer may have been lost: the call is repeated.
    Repeat(String),
    Refused,
    Failed(Status),
}

fn judged(status: Status) -> Lost {
    match status.code() {
        Code::Unauthenticated | Code::PermissionDenied => Lost::Refused,
        Code::Unavailable
        | Code::DeadlineExceeded
        | Code::Cancelled
        | Code::Aborted
        | Code::Unknown => Lost::Repeat(format!("{}: {}", status.code(), status.message())),
        _ => Lost::Failed(status),
    }
}

/// A call id: made once, by the client, for one call.
pub fn new_call_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

impl DoorClient {
    pub fn new(link: Link, patience: Patience) -> Self {
        Self { link, patience }
    }

    /// A hook's report: the event and the program's own words, answered with what the hook prints.
    pub async fn report(&self, event: &str, input: Vec<u8>) -> Result<Vec<u8>, ToolsError> {
        let request = wire::ReportRequest {
            call_id: new_call_id(),
            event: event.to_owned(),
            input,
        };
        let answer = self
            .repeating(self.patience.call, |mut door| {
                let request = request.clone();
                async move { door.report(request).await.map(tonic::Response::into_inner) }
            })
            .await?;
        Ok(answer.output)
    }

    /// An ask for permission. `call_id`, when the program has an id of its own for the call, is the
    /// call's id too, so that the same call asked again is the same ask.
    pub async fn ask(
        &self,
        call_id: Option<String>,
        tool: &str,
        input: Vec<u8>,
        options: Vec<String>,
    ) -> Result<wire::ask_answer::Answer, ToolsError> {
        let request = wire::AskRequest {
            call_id: call_id.unwrap_or_else(new_call_id),
            tool: tool.to_owned(),
            input,
            options,
        };
        let call = request.call_id.clone();
        self.repeating(self.patience.call, |mut door| {
            let request = request.clone();
            async move {
                door.ask_permission(request)
                    .await
                    .map(tonic::Response::into_inner)
            }
        })
        .await?
        .answer
        .ok_or(ToolsError::EmptyAnswer { call })
    }

    /// One of ctxloom's tools.
    pub async fn tool(
        &self,
        tool: wire::tool_request::Tool,
    ) -> Result<wire::tool_answer::Answer, ToolsError> {
        let request = wire::ToolRequest {
            call_id: new_call_id(),
            tool: Some(tool),
        };
        let call = request.call_id.clone();
        self.repeating(self.patience.call, |mut door| {
            let request = request.clone();
            async move {
                door.use_tool(request)
                    .await
                    .map(tonic::Response::into_inner)
            }
        })
        .await?
        .answer
        .ok_or(ToolsError::EmptyAnswer { call })
    }

    async fn connect(&self) -> Result<Door, String> {
        let record = &self.link.record;
        let channel = local_dial::pinned_channel(
            &record.endpoint.url(),
            &record.cert,
            self.patience.connect,
            Keepalive::default(),
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(
            AgentDoorClient::with_interceptor(channel, BearerInterceptor::new(&record.bearer))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
        )
    }

    /// Makes the call with `send`, over a connection of its own for each try; a try whose answer is
    /// lost, or never comes, is followed by another, up to the bound.
    async fn repeating<T, F, Fut>(&self, per_try: Duration, mut send: F) -> Result<T, ToolsError>
    where
        F: FnMut(Door) -> Fut,
        Fut: Future<Output = Result<T, Status>>,
    {
        let mut last = String::new();
        for attempt in 1..=self.patience.attempts {
            if attempt > 1 {
                tokio::time::sleep(self.patience.pause * (attempt - 1)).await;
            }
            let door = match self.connect().await {
                Ok(door) => door,
                Err(why) => {
                    last = why;
                    continue;
                }
            };
            match tokio::time::timeout(per_try, send(door)).await {
                Err(_) => last = "no answer in time".to_owned(),
                Ok(Ok(answer)) => return Ok(answer),
                Ok(Err(status)) => match judged(status) {
                    Lost::Repeat(why) => last = why,
                    Lost::Refused => return Err(ToolsError::KeyRefused),
                    Lost::Failed(status) => {
                        return Err(ToolsError::CallFailed {
                            status: status.code().to_string(),
                            ext_err_txt: status.message().to_owned(),
                        })
                    }
                },
            }
        }
        Err(ToolsError::RunnerGone {
            attempts: self.patience.attempts,
            ext_err_txt: last,
        })
    }
}
