//! The daemon's commands to runs, over the runners' own connections: angzarr's `Registry::remote("run", Remote::new(ToRuns))`. Each command
//! goes to the runner that serves the run whose stream it names, through angzarr's generated client over that runner's attachment
//! ([`Attached`]). What comes of it:
//!
//! - *The runner answers*: its answer is the answer (a refusal of the run's, or that its store takes nothing now, which angzarr tries again).
//! - *No runner is attached and the run has not ended*: `ANGZARR_REASON_HANDLER_UNAVAILABLE` under the transport's cause. angzarr
//!   holds the event and tries again; no try is counted against it, and the verdict before each try may find the run over by then.
//! - *The connection is cut, or nothing answers in time*: the same. The command's id makes the repeat harmless.
//! - *No runner is attached and the run is over* (its end is on record, or a later run is the present one): the answer that the run is
//!   over, so that what follows in the stream is not held back for a run that will never answer. A message is refused as the run
//!   refuses one (`RunIsOver`); a command that asks something of a run that has ended (a stop, a clear, an answer) needs nothing and
//!   is accepted with nothing recorded. [inferred]

use std::sync::Arc;

use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_result::Answer;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    Accepted, AcceptedSync, CommandResult, CommandSyncResult, HandleSyncRequest, RecordSyncRequest,
};
use angzarr_embedded::markup::pack_message;
use angzarr_embedded::v1::{CommandBook, Cover, EventBook, ReferenceBook};
use angzarr_embedded::{BoxFuture, CodedError, CommandHandlerCoordinatorService, Deadline};
use angzarr_embedded_host::{RemoteCoordinator, TokioTime};
use angzarr_proto_status::call::{unavailable, TRANSPORT};
use runner_wire::MAX_MESSAGE;
use tonic::transport::Channel;

use crate::attach::Attached;

/// The aggregate whose commands these are.
const RUN: &str = "run";

/// Whether the run whose stream has this root is over: its end is on record, or a later run is the present one. The daemon says; a run it
/// does not know is over.
pub type IsOver = Arc<dyn Fn(&[u8]) -> bool + Send + Sync>;

/// The daemon's way to the runs of the runners that are attached.
#[derive(Clone)]
pub struct ToRuns {
    attached: Attached,
    over: IsOver,
}

impl ToRuns {
    pub fn new(attached: Attached, over: IsOver) -> ToRuns {
        ToRuns { attached, over }
    }
}

/// How a call finds its way: through a runner, or answered here.
enum Way {
    Through(Box<RemoteCoordinator<Channel>>),
    Over,
}

impl ToRuns {
    fn way(&self, cover: Option<&Cover>) -> Result<Way, CodedError> {
        let root = cover
            .and_then(|c| c.root.as_ref())
            .map(|r| r.value.to_vec())
            .unwrap_or_default();
        if let Some(channel) = self.attached.runner_of_run(&root) {
            return Ok(Way::Through(Box::new(RemoteCoordinator::new(
                RUN,
                CommandHandlerCoordinatorServiceClient::new(channel)
                    .max_decoding_message_size(MAX_MESSAGE)
                    .max_encoding_message_size(MAX_MESSAGE),
                Arc::new(TokioTime::new()),
            ))));
        }
        if (self.over)(&root) {
            return Ok(Way::Over);
        }
        Err(unavailable(RUN, TRANSPORT))
    }
}

/// What a run that is over says to a command.
fn over_answer(book: &CommandBook) -> CommandResult {
    let message = book
        .page
        .as_ref()
        .and_then(|page| page.payload.as_ref())
        .is_some_and(|any| any.type_url.ends_with("ctxloom.next.run.v1.PostMessage"));
    CommandResult {
        serialization: None,
        answer: Some(if message {
            Answer::Refused(pack_message(run::domain::RunIsOver {
                ending: words::domain::Ending::Lost,
            }))
        } else {
            Answer::Accepted(Accepted {
                events: Some(EventBook::default()),
                delivery: 0,
            })
        }),
    }
}

impl CommandHandlerCoordinatorService for ToRuns {
    fn handle<'a>(
        &'a self,
        book: &'a CommandBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandResult, CodedError>> {
        Box::pin(async move {
            match self.way(book.cover.as_ref())? {
                Way::Through(port) => port.handle(book, deadline).await,
                Way::Over => Ok(over_answer(book)),
            }
        })
    }

    fn handle_sync<'a>(
        &'a self,
        request: &'a HandleSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandSyncResult, CodedError>> {
        Box::pin(async move {
            let cover = request.command.as_ref().and_then(|c| c.cover.as_ref());
            match self.way(cover)? {
                Way::Through(port) => port.handle_sync(request, deadline).await,
                // Nobody waits for a run that is over: the daemon sends no command in sync to a run.
                Way::Over => Err(unavailable(RUN, TRANSPORT)),
            }
        })
    }

    fn record<'a>(
        &'a self,
        book: &'a ReferenceBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<Accepted, CodedError>> {
        Box::pin(async move {
            match self.way(book.cover.as_ref())? {
                Way::Through(port) => port.record(book, deadline).await,
                Way::Over => Ok(Accepted {
                    events: Some(EventBook::default()),
                    delivery: 0,
                }),
            }
        })
    }

    fn record_sync<'a>(
        &'a self,
        request: &'a RecordSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<AcceptedSync, CodedError>> {
        Box::pin(async move {
            let cover = request.fact.as_ref().and_then(|c| c.cover.as_ref());
            match self.way(cover)? {
                Way::Through(port) => port.record_sync(request, deadline).await,
                Way::Over => Err(unavailable(RUN, TRANSPORT)),
            }
        })
    }
}
