//! What is read of the sessions domain's stored events: the rules that make
//! an event written in an old shape the current one, at read time, for every
//! reader (the aggregate's load, each projector, each policy). The store is
//! never rewritten.
//!
//! Each stored event type that ever changed shape is a tidemark registry over
//! protobuf bytes: one frozen type per old version, one forward step to the
//! next, and a detector that tells a payload's version from its bytes (a
//! message carries none). angzarr's [`Upcaster`] is only where each registry
//! is hooked in, through the one adapter, [`Versions`].

use std::any::Any as StdAny;

use angzarr_embedded::{Any, PayloadError, UpcastError, Upcaster};
use coded_diagnostic::Report;
use prost::Message;
use tidemark::Registry;
use tidemark_prost::Decoders;

use crate::SESSION_DOMAIN;

/// What the woken agent reads first of a message that was recorded as an
/// inform, the delivery that no longer exists: that it is old, and why it
/// wakes it once.
pub const INFORM_RECAST_NOTE: &str =
    "This message was an inform before ctxloom was upgraded; it wakes you once now.";

/// The retired value of `Delivery`, `DELIVERY_INFORM`: recorded, no wake, read
/// at the next turn.
const INFORM: i32 = 1;

/// The attempt a `TitleFailed` recorded before attempts were numbered is: the
/// one failure per retitle id that its key allowed.
pub const RECAST_TITLE_ATTEMPT: u32 = 1;

/// The first version of a stored event that has more than one.
const FIRST: u32 = 1;
/// The current version of every such event: the one this build writes.
const CURRENT: u32 = 2;

const MESSAGE_SENT: &str = "ctxloom.sessions.v1.MessageSent";
const TITLE_FAILED: &str = "ctxloom.sessions.v1.TitleFailed";

/// A stored event type's registry, with what loads a payload through it: the
/// one adapter between an angzarr rule (a payload in, a payload out) and
/// tidemark (a version's bytes in, the current object out).
struct Versions<C> {
    registry: Registry<C>,
    decoders: Decoders,
    /// The version a payload's bytes are, since a message carries none.
    detect: fn(&[u8]) -> Result<u32, prost::DecodeError>,
    /// The type name the rule is registered for, named in the error of a
    /// payload no step carries up.
    rule: &'static str,
}

impl<C: StdAny + Message> Versions<C> {
    /// `stored` as the current version: a payload already current is returned
    /// as stored, byte for byte; an older one is carried up by the registry
    /// and encoded.
    fn recast(&self, stored: &Any) -> Result<Any, UpcastError> {
        let version = (self.detect)(&stored.value).map_err(|error| {
            UpcastError::Payload(PayloadError::Decode {
                type_url: stored.type_url.clone(),
                error,
            })
        })?;
        if version == CURRENT {
            return Ok(stored.clone());
        }
        let migrated = tidemark_prost::load(&self.registry, &self.decoders, &stored.value, version)
            .map_err(|error| UpcastError::Rule {
                source: self.rule.to_string(),
                error: Report::of(&error),
            })?;
        Ok(Any {
            type_url: stored.type_url.clone(),
            value: tidemark_prost::encode(&migrated.object),
        })
    }
}

/// The sessions domain's upcaster, with every rule the domain has. The one
/// constructor every registry of the domain uses, so no reader of a stored
/// session stream sees an old shape.
pub fn session_upcaster() -> Upcaster {
    let sent = message_sent();
    let failed = title_failed();
    Upcaster::new("sessions-upcaster", SESSION_DOMAIN)
        .on_event(MESSAGE_SENT, move |stored| sent.recast(stored))
        .on_event(TITLE_FAILED, move |stored| failed.recast(stored))
}

/// `MessageSent` version 1: its delivery may be the retired inform, which the
/// current type, holding the enum, has no value for. A frozen version never
/// changes.
#[derive(Clone, PartialEq, prost::Message)]
struct MessageSentV1 {
    #[prost(string, tag = "1")]
    message_id: String,
    #[prost(int32, tag = "2")]
    delivery: i32,
    #[prost(string, tag = "3")]
    text: String,
    #[prost(message, optional, tag = "4")]
    sender: Option<sessions_proto::v1::SessionRef>,
    #[prost(string, optional, tag = "5")]
    in_reply_to: Option<String>,
}

/// 1 to 2: an inform becomes a wake whose text opens with
/// [`INFORM_RECAST_NOTE`]; any other delivery is carried as it is.
impl From<MessageSentV1> for sessions_proto::v1::MessageSent {
    fn from(old: MessageSentV1) -> Self {
        let inform = old.delivery == INFORM;
        Self {
            message_id: old.message_id,
            delivery: if inform {
                sessions_proto::v1::Delivery::Wake.into()
            } else {
                old.delivery
            },
            text: if inform {
                format!("{INFORM_RECAST_NOTE}\n{}", old.text)
            } else {
                old.text
            },
            sender: old.sender,
            in_reply_to: old.in_reply_to,
        }
    }
}

fn message_sent() -> Versions<sessions_proto::v1::MessageSent> {
    Versions {
        registry: Registry::builder(FIRST, CURRENT)
            .forward::<MessageSentV1, sessions_proto::v1::MessageSent>(FIRST)
            .build()
            .unwrap_or_else(|e| panic!("the MessageSent versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<MessageSentV1>(FIRST)
            .at::<sessions_proto::v1::MessageSent>(CURRENT),
        detect: |bytes| {
            let held = MessageSentV1::decode(bytes)?;
            Ok(if held.delivery == INFORM {
                FIRST
            } else {
                CURRENT
            })
        },
        rule: MESSAGE_SENT,
    }
}

/// `TitleFailed` version 1, as commit 5c38e635a wrote it: a retitle and a
/// reason. A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct TitleFailedV1 {
    #[prost(string, tag = "1")]
    retitle: String,
    #[prost(string, tag = "2")]
    reason: String,
}

/// 1 to 2: such a failure was terminal ("not owed again"), so it needs a
/// change rather than a retry; the one failure per retitle its key allowed
/// makes it attempt one; the inputs, never recorded, stay empty.
impl From<TitleFailedV1> for sessions_proto::v1::TitleFailed {
    fn from(old: TitleFailedV1) -> Self {
        Self {
            retitle: old.retitle,
            reason: old.reason,
            attempt: RECAST_TITLE_ATTEMPT,
            kind: sessions_proto::v1::TitleFailureKind::NeedsChange.into(),
            inputs: String::new(),
        }
    }
}

fn title_failed() -> Versions<sessions_proto::v1::TitleFailed> {
    Versions {
        registry: Registry::builder(FIRST, CURRENT)
            .forward::<TitleFailedV1, sessions_proto::v1::TitleFailed>(FIRST)
            .build()
            .unwrap_or_else(|e| panic!("the TitleFailed versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<TitleFailedV1>(FIRST)
            .at::<sessions_proto::v1::TitleFailed>(CURRENT),
        // Version 1 wrote neither attempt, kind nor inputs; every later one
        // writes the kind.
        detect: |bytes| {
            let held = sessions_proto::v1::TitleFailed::decode(bytes)?;
            let written = held.attempt != 0
                || held.kind != i32::from(sessions_proto::v1::TitleFailureKind::Unspecified)
                || !held.inputs.is_empty();
            Ok(if written { CURRENT } else { FIRST })
        },
        rule: TITLE_FAILED,
    }
}

/// The page the pre-upgrade daemon recorded for a message sent as an inform
/// at `sequence`: the wire event with the retired delivery, as the old
/// schema wrote it. A fixture for the tests of what reads a stored stream.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_inform(sequence: u64, id: &str, text: &str) -> angzarr_embedded::v1::EventPage {
    use angzarr_embedded::v1::event_meta::Causation;
    use angzarr_embedded::v1::{event_page, CommandCause, EventMeta, EventPage, Uuid};
    let stored = MessageSentV1 {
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
