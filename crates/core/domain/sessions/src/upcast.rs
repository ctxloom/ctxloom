//! What is read of the sessions domain's stored events: the rules that make
//! an event written in an old shape the current one, at read time, for every
//! reader (the aggregate's load, each projector, each policy). The store is
//! never rewritten.

use angzarr_embedded::{Any, PayloadError, UpcastError, Upcaster};
use prost::Message;

use crate::SESSION_DOMAIN;

/// What the woken agent reads first of a message that was recorded as an
/// inform, the delivery that no longer exists: that it is old, and why it
/// wakes it once.
pub const INFORM_RECAST_NOTE: &str =
    "This message was an inform before ctxloom was upgraded; it wakes you once now.";

/// The retired value of `Delivery`, `DELIVERY_INFORM`: recorded, no wake, read
/// at the next turn.
const INFORM: i32 = 1;

/// The sessions domain's upcaster, with every rule the domain has. The one
/// constructor every registry of the domain uses, so no reader of a stored
/// session stream sees an old shape.
pub fn session_upcaster() -> Upcaster {
    Upcaster::new("sessions-upcaster", SESSION_DOMAIN)
        .on_event("ctxloom.sessions.v1.MessageSent", recast_inform)
}

/// A `MessageSent` recorded with the retired delivery inform becomes a wake
/// whose text opens with [`INFORM_RECAST_NOTE`]; any other leaves as stored.
/// Read on the wire type, which holds the delivery as the number it was
/// stored as, since the domain's own type has no such value.
fn recast_inform(stored: &Any) -> Result<Any, UpcastError> {
    let mut sent = sessions_proto::v1::MessageSent::decode(&stored.value[..]).map_err(|error| {
        UpcastError::Payload(PayloadError::Decode {
            type_url: stored.type_url.clone(),
            error,
        })
    })?;
    if sent.delivery != INFORM {
        return Ok(stored.clone());
    }
    sent.delivery = sessions_proto::v1::Delivery::Wake.into();
    sent.text = format!("{INFORM_RECAST_NOTE}\n{}", sent.text);
    Ok(Any {
        type_url: stored.type_url.clone(),
        value: sent.encode_to_vec(),
    })
}

/// The page the pre-upgrade daemon recorded for a message sent as an inform
/// at `sequence`: the wire event with the retired delivery, as the old
/// schema wrote it. A fixture for the tests of what reads a stored stream.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_inform(sequence: u64, id: &str, text: &str) -> angzarr_embedded::v1::EventPage {
    use angzarr_embedded::v1::event_meta::Causation;
    use angzarr_embedded::v1::{event_page, CommandCause, EventMeta, EventPage, Uuid};
    let stored = sessions_proto::v1::MessageSent {
        message_id: id.to_string(),
        delivery: INFORM,
        text: text.to_string(),
        sender: None,
        in_reply_to: None,
    };
    let command =
        Uuid::from_bytes([u8::try_from(sequence).unwrap_or(u8::MAX).saturating_add(1); 16]);
    EventPage {
        sequence,
        body: Some(event_page::Body::Event(Any {
            type_url: <sessions_proto::v1::MessageSent as prost::Name>::type_url(),
            value: stored.encode_to_vec(),
        })),
        meta: Some(EventMeta {
            causation: Some(Causation::Command(CommandCause {
                command_id: Some(command.clone()),
            })),
            correlation_id: Some(command),
            recorded_at: Some(angzarr_embedded::Timestamp {
                seconds: 100 + i64::try_from(sequence).unwrap_or(0),
                nanos: 0,
            }),
            rules_version: <crate::SessionAggregate as angzarr_embedded::Domain>::RULES_VERSION
                .to_string(),
        }),
    }
}

#[cfg(test)]
#[path = "upcast.test.rs"]
mod tests;
