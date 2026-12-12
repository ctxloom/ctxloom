//! The daemon's streams to its runners ([`RunnerStreams`]) over the serving
//! adapter's registry of attached runners: each [`Down`] said as the runner
//! protocol's message, citing the recorded page that asks it (design 3.2,
//! 3.3), and the registry's refusal to send said as the feed's. The registry
//! speaks the wire alone; this is where the feed's vocabulary meets it.

use std::sync::Arc;
use std::time::Duration;

use agent_feed_port::{Cause, ChildMessage, FeedError, MessageDelivery};
use daemon_api_grpc::{Registry, Unsent};
use daemon_application::{Down, RunnerStreams};
use daemon_proto::ctxloom::r#type::v1::Delivery;
use daemon_proto::google::protobuf::Duration as WireDuration;
use daemon_proto::runner::{self as v1, attach_response, StopMode};

/// [`RunnerStreams`] over a [`Registry`].
pub struct RegistryStreams {
    registry: Arc<Registry>,
}

impl RegistryStreams {
    pub fn new(registry: Arc<Registry>) -> RegistryStreams {
        RegistryStreams { registry }
    }
}

fn wire(cause: &Cause) -> v1::Cause {
    v1::Cause {
        stream: cause.stream.clone(),
        sequence: cause.sequence,
    }
}

fn wire_duration(duration: Duration) -> WireDuration {
    WireDuration {
        seconds: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(duration.subsec_nanos()).unwrap_or(0),
    }
}

/// The Turn stream's feed of `message`, citing the page that queued it.
pub(crate) fn feed_of(cause: &Cause, message: ChildMessage, delivery: MessageDelivery) -> v1::Feed {
    let delivery = match delivery {
        MessageDelivery::Wake => Delivery::Wake,
        MessageDelivery::Steer => Delivery::Steer,
        MessageDelivery::Urgent => Delivery::Urgent,
        MessageDelivery::Interrupt => Delivery::Interrupt,
    };
    v1::Feed {
        message_id: message.id,
        text: message.text,
        delivery: delivery.into(),
        sequence: cause.sequence,
        cause: Some(wire(cause)),
    }
}

impl RunnerStreams for RegistryStreams {
    fn tell(&self, run: &str, down: Down) -> Result<(), FeedError> {
        let sent = match down {
            // A turn is named by the page that queued it: a steer joined to
            // it goes down the same Turn stream (design 3.3).
            Down::Feed {
                cause,
                turn,
                message,
                delivery,
            } => self
                .registry
                .feed(run, &turn.to_string(), feed_of(&cause, message, delivery)),
            Down::Clear { clearing } => self
                .registry
                .send(
                    run,
                    attach_response::Kind::Clear(v1::Clear {
                        clear_id: clearing.clear_id,
                        cause: Some(wire(&clearing.cause)),
                    }),
                )
                .map(drop),
            // The Turn stream's `Interrupt` cites nothing: the control
            // stream's interrupting stop carries the cause.
            Down::Interrupt { cause } => self
                .registry
                .send(
                    run,
                    attach_response::Kind::Stop(v1::Stop {
                        cause: Some(wire(&cause)),
                        mode: StopMode::Interrupt.into(),
                    }),
                )
                .map(drop),
            Down::Close { grace, cause } => self
                .registry
                .send(
                    run,
                    attach_response::Kind::Close(v1::Close {
                        cause: cause.as_ref().map(wire),
                        grace: Some(wire_duration(grace)),
                    }),
                )
                .map(drop),
        };
        sent.map_err(|unsent| match unsent {
            Unsent::NotAttached(_) => FeedError::RunnerDetached {
                run: run.to_string(),
            },
            Unsent::Backlogged(_) => FeedError::RunnerBacklogged {
                run: run.to_string(),
            },
        })
    }

    fn refused(&self, run: &str) -> Vec<String> {
        self.registry.refused(run)
    }
}

#[cfg(test)]
#[path = "runner_streams.test.rs"]
mod tests;
