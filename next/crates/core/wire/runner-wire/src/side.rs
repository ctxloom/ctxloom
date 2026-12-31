//! The two sides as traits: what the runner asks ([`RunnerAsks`]) and what the daemon answers ([`DaemonAnswers`]), and the
//! pure rule that turns a request into a call of the second ([`answer`]).

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::wire::{
    self, request::Ask, ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild,
    CloseChild, ListWorkers, OpenChild, SendMessage, Sent, StopChild, Workers,
};
use crate::{compatible, spoken, AskError, Refusal};

/// Who asks, as the daemon is told: the worker that the runner names, and the call's id (empty for a question).
/// Behind the one shared key the daemon can only believe the worker; the seam for a key for each runner stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub worker: String,
    pub call: String,
}

/// What the daemon is: it answers each request, and says no with a typed [`Refusal`]. It sets who sends from the
/// connection and the worker that is named, never from the words of the request. A request that changes something is
/// the command that has `who.call` for its id, so that the same call, repeated, changes nothing twice.
pub trait DaemonAnswers: Send + Sync {
    fn open_child(&self, who: Who, ask: OpenChild) -> BoxFuture<'_, Result<ChildOpened, Refusal>>;
    fn send_message(&self, who: Who, ask: SendMessage) -> BoxFuture<'_, Result<Sent, Refusal>>;
    fn stop_child(&self, who: Who, ask: StopChild) -> BoxFuture<'_, Result<ChildStopped, Refusal>>;
    fn clear_child(
        &self,
        who: Who,
        ask: ClearChild,
    ) -> BoxFuture<'_, Result<ChildCleared, Refusal>>;
    fn close_child(&self, who: Who, ask: CloseChild)
        -> BoxFuture<'_, Result<ChildClosed, Refusal>>;
    fn list_workers(&self, who: Who) -> BoxFuture<'_, Result<Workers, Refusal>>;
}

/// What the runner asks, as its worker's: the worker is named by the asker itself. A change carries the call's id, made once by
/// the caller and kept while it repeats.
pub trait RunnerAsks: Send + Sync {
    fn open_child(
        &self,
        call: String,
        ask: OpenChild,
    ) -> BoxFuture<'_, Result<ChildOpened, AskError>>;
    fn send_message(&self, call: String, ask: SendMessage)
        -> BoxFuture<'_, Result<Sent, AskError>>;
    fn stop_child(
        &self,
        call: String,
        ask: StopChild,
    ) -> BoxFuture<'_, Result<ChildStopped, AskError>>;
    fn clear_child(
        &self,
        call: String,
        ask: ClearChild,
    ) -> BoxFuture<'_, Result<ChildCleared, AskError>>;
    fn close_child(
        &self,
        call: String,
        ask: CloseChild,
    ) -> BoxFuture<'_, Result<ChildClosed, AskError>>;
    fn list_workers(&self) -> BoxFuture<'_, Result<Workers, AskError>>;
    /// The protocol version that the daemon speaks, as it says in any answer: asked without asking it anything, so that a runner finds
    /// out that its daemon was replaced also when it missed the notice. A side that cannot ask says so.
    fn daemon_protocol(&self) -> BoxFuture<'_, Result<u32, AskError>> {
        Box::pin(async {
            Err(AskError::Garbled {
                why: "this side cannot ask the daemon's protocol".to_owned(),
            })
        })
    }
}

/// The daemon's answer to a request, whole: the rule of the protocol and the routing, with no I/O. An unequal protocol is
/// refused before anything is served; an empty request is a refusal that says so.
pub async fn answer(daemon: &dyn DaemonAnswers, request: wire::Request) -> wire::Answer {
    use wire::answer::Outcome;
    let outcome = if compatible(request.protocol, spoken()) {
        serve(daemon, request).await
    } else {
        Err(Refusal::ProtocolUnequal {
            runner: request.protocol,
            daemon: spoken(),
        })
    };
    let outcome = outcome.unwrap_or_else(|refusal| Outcome::Refusal(refusal.to_wire()));
    wire::Answer {
        protocol: spoken(),
        outcome: Some(outcome),
    }
}

async fn serve(
    daemon: &dyn DaemonAnswers,
    request: wire::Request,
) -> Result<wire::answer::Outcome, Refusal> {
    use wire::answer::Outcome;
    let who = Who {
        worker: request.worker,
        call: request.call,
    };
    Ok(match request.ask {
        Some(Ask::OpenChild(ask)) => Outcome::ChildOpened(daemon.open_child(who, ask).await?),
        Some(Ask::SendMessage(ask)) => Outcome::Sent(daemon.send_message(who, ask).await?),
        Some(Ask::StopChild(ask)) => Outcome::ChildStopped(daemon.stop_child(who, ask).await?),
        Some(Ask::ClearChild(ask)) => Outcome::ChildCleared(daemon.clear_child(who, ask).await?),
        Some(Ask::CloseChild(ask)) => Outcome::ChildClosed(daemon.close_child(who, ask).await?),
        Some(Ask::ListWorkers(ListWorkers {})) => Outcome::Workers(daemon.list_workers(who).await?),
        None => {
            return Err(Refusal::Unknown {
                name: "empty_request".to_owned(),
                args: std::collections::BTreeMap::new(),
            })
        }
    })
}

/// The runner's end of a request and its answer, with the daemon called in the same process: for a test, and for a
/// daemon that serves its own workers. The bytes of the wire do not exist; the protocol check and the routing are the same.
pub struct Direct {
    daemon: Arc<dyn DaemonAnswers>,
    worker: String,
    protocol: u32,
}

impl Direct {
    pub fn new(daemon: Arc<dyn DaemonAnswers>, worker: impl Into<String>) -> Self {
        Self {
            daemon,
            worker: worker.into(),
            protocol: spoken(),
        }
    }

    /// A runner of another protocol version, for a test of the refusal.
    #[must_use]
    pub fn speaking(mut self, protocol: u32) -> Self {
        self.protocol = protocol;
        self
    }

    async fn ask(&self, call: String, ask: Ask) -> Result<wire::answer::Outcome, AskError> {
        let request = wire::Request {
            protocol: self.protocol,
            worker: self.worker.clone(),
            call,
            ask: Some(ask),
        };
        outcome_of(answer(self.daemon.as_ref(), request).await)
    }
}

/// The outcome of an answer, or why there is none: a refusal, or an answer of another protocol, or none at all.
pub fn outcome_of(answer: wire::Answer) -> Result<wire::answer::Outcome, AskError> {
    if !compatible(spoken(), answer.protocol) {
        return Err(AskError::Refused(Refusal::ProtocolUnequal {
            runner: spoken(),
            daemon: answer.protocol,
        }));
    }
    match answer.outcome {
        Some(wire::answer::Outcome::Refusal(refusal)) => Err(Refusal::from_wire(refusal).into()),
        Some(outcome) => Ok(outcome),
        None => Err(AskError::Garbled {
            why: "the answer holds nothing".to_owned(),
        }),
    }
}

fn unexpected(asked: &str) -> AskError {
    AskError::Garbled {
        why: format!("the answer is not the one to {asked}"),
    }
}

/// The request that asks for `ask` as the runner of `worker`, speaking [`spoken`].
pub fn request(worker: &str, call: String, ask: Ask) -> wire::Request {
    wire::Request {
        protocol: spoken(),
        worker: worker.to_owned(),
        call,
        ask: Some(ask),
    }
}

/// The typed answer to each kind of request, from an outcome; the one that is not the kind asked for is garbled.
pub mod expect {
    use super::{unexpected, AskError};
    use crate::wire::{
        answer::Outcome, ChildCleared, ChildClosed, ChildOpened, ChildStopped, Sent, Workers,
    };

    pub fn child_opened(outcome: Outcome) -> Result<ChildOpened, AskError> {
        match outcome {
            Outcome::ChildOpened(a) => Ok(a),
            _ => Err(unexpected("open a child")),
        }
    }
    pub fn sent(outcome: Outcome) -> Result<Sent, AskError> {
        match outcome {
            Outcome::Sent(a) => Ok(a),
            _ => Err(unexpected("send a message")),
        }
    }
    pub fn child_stopped(outcome: Outcome) -> Result<ChildStopped, AskError> {
        match outcome {
            Outcome::ChildStopped(a) => Ok(a),
            _ => Err(unexpected("stop a child")),
        }
    }
    pub fn child_cleared(outcome: Outcome) -> Result<ChildCleared, AskError> {
        match outcome {
            Outcome::ChildCleared(a) => Ok(a),
            _ => Err(unexpected("clear a child")),
        }
    }
    pub fn child_closed(outcome: Outcome) -> Result<ChildClosed, AskError> {
        match outcome {
            Outcome::ChildClosed(a) => Ok(a),
            _ => Err(unexpected("close a child")),
        }
    }
    pub fn workers(outcome: Outcome) -> Result<Workers, AskError> {
        match outcome {
            Outcome::Workers(a) => Ok(a),
            _ => Err(unexpected("list the workers")),
        }
    }
}

impl RunnerAsks for Direct {
    fn open_child(
        &self,
        call: String,
        ask: OpenChild,
    ) -> BoxFuture<'_, Result<ChildOpened, AskError>> {
        Box::pin(async move { expect::child_opened(self.ask(call, Ask::OpenChild(ask)).await?) })
    }
    fn send_message(
        &self,
        call: String,
        ask: SendMessage,
    ) -> BoxFuture<'_, Result<Sent, AskError>> {
        Box::pin(async move { expect::sent(self.ask(call, Ask::SendMessage(ask)).await?) })
    }
    fn stop_child(
        &self,
        call: String,
        ask: StopChild,
    ) -> BoxFuture<'_, Result<ChildStopped, AskError>> {
        Box::pin(async move { expect::child_stopped(self.ask(call, Ask::StopChild(ask)).await?) })
    }
    fn clear_child(
        &self,
        call: String,
        ask: ClearChild,
    ) -> BoxFuture<'_, Result<ChildCleared, AskError>> {
        Box::pin(async move { expect::child_cleared(self.ask(call, Ask::ClearChild(ask)).await?) })
    }
    fn close_child(
        &self,
        call: String,
        ask: CloseChild,
    ) -> BoxFuture<'_, Result<ChildClosed, AskError>> {
        Box::pin(async move { expect::child_closed(self.ask(call, Ask::CloseChild(ask)).await?) })
    }
    fn list_workers(&self) -> BoxFuture<'_, Result<Workers, AskError>> {
        Box::pin(async move {
            expect::workers(
                self.ask(String::new(), Ask::ListWorkers(ListWorkers {}))
                    .await?,
            )
        })
    }
}
