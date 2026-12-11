//! The runner's link to the daemon that spawned it (design 3.2, 3.3, 3.6):
//! it dials the daemon's one listener, attaches with its bootstrap token and
//! keeps the attach key it is answered in memory alone, is handed its launch
//! context, and from then on carries the daemon's orders to the machine and
//! the machine's facts and answers up: each fact a `Record` of the runner's
//! own, in the order it happened, under the key the daemon's recorder uses
//! ([`super::record_of`]).

use std::sync::mpsc::Sender;
use std::time::Duration;

use daemon_proto::ctxloom::r#type::v1::Delivery as WireDelivery;
use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::{
    self as v1, attach_request, attach_response, turn_request, turn_response, AttachRequest,
    AttachResponse, Hello, TurnRequest,
};
use runner_core::{Applied, Cause, Delivery, Message, Queued, Took};
use runs_application::Identity;
use tokio::sync::{mpsc, oneshot};
use tonic::transport::Channel;

use super::machine::{Input, Order, Upward};

/// How long the daemon's listener is given to answer the dial.
pub(crate) const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// How many messages up the control stream may wait unsent.
const CONTROL_UP: usize = 64;

/// Why the link could not be made.
#[derive(Debug)]
pub(crate) enum Unlinked {
    /// The daemon refused or broke the attach.
    Attach(tonic::Status),
    /// The control stream ended before the daemon's welcome and launch.
    NoWelcome,
    /// The daemon sent the runner away.
    Dismissed(i32),
}

/// `message` as a request presenting `bearer`.
pub(crate) fn presenting<T>(message: T, bearer: &str) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    if let Ok(value) = format!("Bearer {bearer}").parse() {
        request.metadata_mut().insert("authorization", value);
    }
    request
}

fn cause_of(cause: Option<v1::Cause>) -> Cause {
    let cause = cause.unwrap_or_default();
    Cause {
        stream: cause.stream,
        sequence: cause.sequence,
    }
}

fn delivery_of(delivery: i32) -> Delivery {
    match WireDelivery::try_from(delivery).unwrap_or(WireDelivery::Wake) {
        WireDelivery::Steer => Delivery::Steer,
        WireDelivery::Urgent => Delivery::Urgent,
        WireDelivery::Interrupt => Delivery::Interrupt,
        WireDelivery::Wake | WireDelivery::Unspecified => Delivery::Wake,
    }
}

/// The attached link: what the daemon said first, and its control stream.
pub(crate) struct Attached {
    pub attach_key: String,
    pub context: v1::LaunchContext,
    pub down: tonic::Streaming<AttachResponse>,
    pub up: mpsc::Sender<AttachRequest>,
}

/// Attach the runner of `session` with its `bootstrap` bearer: the daemon's
/// welcome (its attach key) and the launch context it offers.
pub(crate) async fn attach(
    channel: Channel,
    bootstrap: &str,
    session: &str,
) -> Result<Attached, Unlinked> {
    let (up, receiver) = mpsc::channel(CONTROL_UP);
    let hello = AttachRequest {
        kind: Some(attach_request::Kind::Hello(Hello {
            session: session.to_string(),
            pid: std::process::id(),
            ..Hello::default()
        })),
    };
    let _ = up.send(hello).await;
    let stream = tonic::codegen::tokio_stream::wrappers::ReceiverStream::new(receiver);
    let mut down = RunnerServiceClient::new(channel)
        .attach(presenting(stream, bootstrap))
        .await
        .map_err(Unlinked::Attach)?
        .into_inner();
    let mut attach_key = None;
    loop {
        let message = down
            .message()
            .await
            .map_err(Unlinked::Attach)?
            .ok_or(Unlinked::NoWelcome)?;
        match message.kind {
            Some(attach_response::Kind::Welcome(welcome)) => attach_key = Some(welcome.attach_key),
            Some(attach_response::Kind::LaunchContext(context)) => {
                let attach_key = attach_key.ok_or(Unlinked::NoWelcome)?;
                return Ok(Attached {
                    attach_key,
                    context,
                    down,
                    up,
                });
            }
            Some(attach_response::Kind::Dismiss(dismiss)) => {
                return Err(Unlinked::Dismissed(dismiss.why))
            }
            _ => {}
        }
    }
}

/// Carry the daemon's orders down to the machine until the control stream
/// ends; then the link is severed.
pub(crate) async fn orders(
    channel: Channel,
    attach_key: String,
    mut down: tonic::Streaming<AttachResponse>,
    machine: Sender<Input>,
) {
    while let Ok(Some(message)) = down.message().await {
        let number = message.number;
        let order = match message.kind {
            Some(attach_response::Kind::TurnReady(ready)) => {
                if let Some(turn) = ready.turn {
                    let (channel, key, machine) =
                        (channel.clone(), attach_key.clone(), machine.clone());
                    tokio::spawn(async move { feeds(channel, key, turn, machine).await });
                }
                None
            }
            Some(attach_response::Kind::Close(close)) => Some(Order::Close(cause_of(close.cause))),
            Some(attach_response::Kind::Stop(stop)) => Some(match stop.mode() {
                v1::StopMode::Interrupt => Order::Interrupt(cause_of(stop.cause)),
                v1::StopMode::Kill | v1::StopMode::Unspecified => Order::Stop(cause_of(stop.cause)),
            }),
            Some(attach_response::Kind::Clear(clear)) => Some(Order::Clear {
                clear_id: clear.clear_id,
                cause: cause_of(clear.cause),
            }),
            // Sent away: nothing recorded asks it, so it cites no page.
            Some(attach_response::Kind::Dismiss(_)) => Some(Order::Stop(cause_of(None))),
            _ => None,
        };
        if let Some(order) = order {
            if machine.send(Input::Control { number, order }).is_err() {
                return;
            }
        }
    }
    let _ = machine.send(Input::Severed);
}

/// One turn's Turn stream: each message fed to the machine, answered up the
/// stream with how the engine took it.
async fn feeds(channel: Channel, attach_key: String, turn: v1::TurnRef, machine: Sender<Input>) {
    let (up, receiver) = mpsc::channel(CONTROL_UP);
    let open = TurnRequest {
        kind: Some(turn_request::Kind::Open(v1::Open { turn: Some(turn) })),
    };
    let _ = up.send(open).await;
    let stream = tonic::codegen::tokio_stream::wrappers::ReceiverStream::new(receiver);
    let Ok(response) = RunnerServiceClient::new(channel)
        .turn(presenting(stream, &attach_key))
        .await
    else {
        return;
    };
    let mut down = response.into_inner();
    while let Ok(Some(message)) = down.message().await {
        let Some(turn_response::Kind::Feed(feed)) = message.kind else {
            continue;
        };
        let (answer, answered) = oneshot::channel();
        let input = Input::Feed {
            cause: cause_of(feed.cause),
            message: Message {
                id: feed.message_id.clone(),
                text: feed.text,
                delivery: delivery_of(feed.delivery),
            },
            answer,
        };
        if machine.send(input).is_err() {
            return;
        }
        let took = answered.await.unwrap_or(Took::NoEngine);
        let _ = up.send(answer_of(feed.message_id, took)).await;
    }
}

/// How the engine took message `id`, as the Turn stream answers it.
fn answer_of(id: String, took: Took) -> TurnRequest {
    let queued = |queued: Queued| match queued {
        Queued::Written => v1::Queued::Written,
        Queued::Held => v1::Queued::Held,
        Queued::Interrupting => v1::Queued::Interrupting,
        Queued::Already => v1::Queued::Already,
    };
    let kind = match took {
        Took::Queued(taken) => turn_request::Kind::Took(v1::Took {
            message_id: id,
            queued: queued(taken).into(),
        }),
        Took::NoEngine => {
            let error = runner_core::RunnerError::NoEngine {
                message: id.clone(),
            };
            turn_request::Kind::Refused(v1::Refused {
                message_id: id,
                why: coded_diagnostic::Diagnostic::code(&error).to_string(),
            })
        }
        Took::Refused { why } => turn_request::Kind::Refused(v1::Refused {
            message_id: id,
            why,
        }),
    };
    TurnRequest { kind: Some(kind) }
}

/// Send what the machine says up, in order, until it says the engine has
/// ended: each fact recorded by `Record` before the next, each answer to an
/// order up the control stream. What is said in the runner's log.
pub(crate) async fn upward(
    channel: Channel,
    attach_key: String,
    who: Identity,
    transcripts: Option<String>,
    control: mpsc::Sender<AttachRequest>,
    mut from_machine: mpsc::UnboundedReceiver<Upward>,
    say: impl Fn(String),
) {
    let mut client = RunnerServiceClient::new(channel);
    while let Some(upward) = from_machine.recv().await {
        match upward {
            Upward::Fact(fact) => {
                for written in runner_core::written(&fact, transcripts.as_deref()) {
                    let request = super::record_of(&written, &who);
                    if let Err(status) = client.record(presenting(request, &attach_key)).await {
                        say(format!("not recorded: {written:?}: {}", status.message()));
                    }
                }
            }
            Upward::Applied { number, applied } => {
                let outcome = match applied {
                    Applied::Done => v1::AppliedOutcome::Done,
                    Applied::NotApplicable => v1::AppliedOutcome::NotApplicable,
                };
                let applied = AttachRequest {
                    kind: Some(attach_request::Kind::Applied(v1::Applied {
                        number,
                        outcome: outcome.into(),
                        why: String::new(),
                    })),
                };
                let _ = control.send(applied).await;
            }
            Upward::Ended => return,
        }
    }
}
