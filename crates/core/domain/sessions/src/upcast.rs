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

/// `Face::Unspecified`: the face a message of version 0 holds, which never
/// wrote one.
const UNSPECIFIED_FACE: i32 = 0;

/// The attempt a `TitleFailed` recorded before attempts were numbered is: the
/// one failure per retitle id that its key allowed.
pub const RECAST_TITLE_ATTEMPT: u32 = 1;

/// The version of every stored session payload: no stamp is carried yet, so
/// every payload is version 0.
const FROM: u32 = tidemark::UNSTAMPED;
/// The version this build writes.
const CURRENT: u32 = 1;

const MESSAGE_SENT: &str = "ctxloom.sessions.v1.MessageSent";
const TITLE_FAILED: &str = "ctxloom.sessions.v1.TitleFailed";
const SESSION_MINTED: &str = "ctxloom.sessions.v1.SessionMinted";

/// A stored event type's registry, with what loads a payload through it: the
/// one adapter between an angzarr rule (a payload in, a payload out) and
/// tidemark (a version's bytes in, the current object out).
struct Versions<C> {
    registry: Registry<C>,
    decoders: Decoders,
    /// The type name the rule is registered for, named in the error of a
    /// payload no step carries up.
    rule: &'static str,
}

impl<C: StdAny + Message + Default + PartialEq> Versions<C> {
    /// `stored` as the current version. A payload the step altered nothing of
    /// is returned as stored, byte for byte (unknown fields kept). The step
    /// always runs for a payload of version 0, so "nothing altered" is the
    /// carried object equal to the payload read as the current type, which
    /// holds any value of an enum.
    fn recast(&self, stored: &Any) -> Result<Any, UpcastError> {
        let migrated = tidemark_prost::load(&self.registry, &self.decoders, &stored.value, FROM)
            .map_err(|error| UpcastError::Rule {
                source: self.rule.to_string(),
                error: Report::of(&error),
            })?;
        let as_read = C::decode(&stored.value[..]).map_err(|error| {
            UpcastError::Payload(PayloadError::Decode {
                type_url: stored.type_url.clone(),
                error,
            })
        })?;
        if as_read == migrated.object {
            return Ok(stored.clone());
        }
        Ok(Any {
            type_url: stored.type_url.clone(),
            value: tidemark_prost::encode(&migrated.object).into(),
        })
    }
}

/// The sessions domain's upcaster, with every rule the domain has. The one
/// constructor every registry of the domain uses, so no reader of a stored
/// session stream sees an old shape.
pub fn session_upcaster() -> Upcaster {
    let sent = message_sent();
    let failed = title_failed();
    let minted = session_minted();
    Upcaster::new("sessions-upcaster", SESSION_DOMAIN)
        .on_event(MESSAGE_SENT, &[MESSAGE_SENT], move |stored| {
            sent.recast(stored)
        })
        .on_event(TITLE_FAILED, &[TITLE_FAILED], move |stored| {
            failed.recast(stored)
        })
        .on_event(SESSION_MINTED, &[SESSION_MINTED], move |stored| {
            minted.recast(stored)
        })
}

/// `MessageSent` version 0: everything written before payloads were stamped,
/// its delivery a number that may be the retired inform, which the current
/// type, holding the enum, has no value for. A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct MessageSentV0 {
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
    // No payload is stamped, so a message recorded in the current shape is
    // read through this type too: the addressing it carries is carried on,
    // not dropped. A message of version 0 never wrote these.
    #[prost(uint32, tag = "6")]
    run: u32,
    #[prost(int32, tag = "7")]
    face: i32,
    #[prost(string, tag = "8")]
    engine: String,
    #[prost(message, optional, tag = "9")]
    sender_turn: Option<sessions_proto::v1::SenderTurn>,
    #[prost(bool, tag = "10")]
    settled: bool,
}

/// 0 to 1: an inform becomes a wake whose text opens with
/// [`INFORM_RECAST_NOTE`]; any other delivery is carried as it is. A message
/// that predates its addressing has no incarnation, and the gated face; one
/// that recorded no face is settled (its consumption is not in this stream).
impl From<MessageSentV0> for sessions_proto::v1::MessageSent {
    fn from(old: MessageSentV0) -> Self {
        let inform = old.delivery == INFORM;
        // No face: the build that wrote it handled delivery its own way.
        let settled = old.settled || old.face == UNSPECIFIED_FACE;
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
            run: old.run,
            face: match old.face {
                UNSPECIFIED_FACE => sessions_proto::v1::Face::Driven.into(),
                face => face,
            },
            engine: old.engine,
            sender_turn: old.sender_turn,
            settled,
        }
    }
}

fn message_sent() -> Versions<sessions_proto::v1::MessageSent> {
    Versions {
        registry: Registry::builder(FROM, CURRENT)
            .forward::<MessageSentV0, sessions_proto::v1::MessageSent>(FROM)
            .build()
            .unwrap_or_else(|e| panic!("the MessageSent versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<MessageSentV0>(FROM)
            .at::<sessions_proto::v1::MessageSent>(CURRENT),
        rule: MESSAGE_SENT,
    }
}

/// `TitleFailed` version 0: everything written before payloads were stamped,
/// the failures of the first shape (a retitle and a reason) and of the typed
/// one alike. A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct TitleFailedV0 {
    #[prost(string, tag = "1")]
    retitle: String,
    #[prost(string, tag = "2")]
    reason: String,
    #[prost(uint32, tag = "3")]
    attempt: u32,
    #[prost(int32, tag = "4")]
    kind: i32,
    #[prost(string, tag = "5")]
    inputs: String,
}

/// 0 to 1: a failure with no kind was terminal ("not owed again"), so it
/// needs a change rather than a retry; with no attempt, the one failure per
/// retitle its key allowed makes it attempt one; the inputs, never recorded,
/// stay empty. A typed, numbered failure is carried as it is.
impl From<TitleFailedV0> for sessions_proto::v1::TitleFailed {
    fn from(old: TitleFailedV0) -> Self {
        let untyped = old.kind == i32::from(sessions_proto::v1::TitleFailureKind::Unspecified);
        Self {
            retitle: old.retitle,
            reason: old.reason,
            attempt: if old.attempt == 0 {
                RECAST_TITLE_ATTEMPT
            } else {
                old.attempt
            },
            kind: if untyped {
                sessions_proto::v1::TitleFailureKind::NeedsChange.into()
            } else {
                old.kind
            },
            inputs: old.inputs,
        }
    }
}

fn title_failed() -> Versions<sessions_proto::v1::TitleFailed> {
    Versions {
        registry: Registry::builder(FROM, CURRENT)
            .forward::<TitleFailedV0, sessions_proto::v1::TitleFailed>(FROM)
            .build()
            .unwrap_or_else(|e| panic!("the TitleFailed versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<TitleFailedV0>(FROM)
            .at::<sessions_proto::v1::TitleFailed>(CURRENT),
        rule: TITLE_FAILED,
    }
}

/// `SessionMinted` version 0: everything written before payloads were
/// stamped, its workspace axis optional (a session minted before the axis was
/// recorded holds none). A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct SessionMintedV0 {
    #[prost(string, tag = "1")]
    harp: String,
    #[prost(string, tag = "2")]
    project_id: String,
    #[prost(string, tag = "3")]
    project_dir: String,
    #[prost(string, tag = "4")]
    output_dir: String,
    #[prost(string, tag = "5")]
    engine: String,
    #[prost(int32, tag = "6")]
    origin: i32,
    #[prost(message, optional, tag = "7")]
    started_at: Option<angzarr_embedded::Timestamp>,
    #[prost(uint32, tag = "8")]
    depth: u32,
    #[prost(message, optional, tag = "9")]
    owner: Option<sessions_proto::v1::SessionRef>,
    #[prost(string, optional, tag = "10")]
    workspace: Option<String>,
    #[prost(string, optional, tag = "11")]
    title: Option<String>,
    #[prost(string, tag = "12")]
    runtime: String,
}

/// 0 to 1: a session with no recorded workspace axis was minted on `none`.
impl From<SessionMintedV0> for sessions_proto::v1::SessionMinted {
    fn from(old: SessionMintedV0) -> Self {
        Self {
            harp: old.harp,
            project_id: old.project_id,
            project_dir: old.project_dir,
            output_dir: old.output_dir,
            engine: old.engine,
            origin: old.origin,
            started_at: old.started_at,
            depth: old.depth,
            owner: old.owner,
            workspace: old
                .workspace
                .filter(|axis| !axis.is_empty())
                .unwrap_or_else(|| isolation_axes::Workspace::None.word().to_string()),
            title: old.title,
            runtime: old.runtime,
        }
    }
}

fn session_minted() -> Versions<sessions_proto::v1::SessionMinted> {
    Versions {
        registry: Registry::builder(FROM, CURRENT)
            .forward::<SessionMintedV0, sessions_proto::v1::SessionMinted>(FROM)
            .build()
            .unwrap_or_else(|e| panic!("the SessionMinted versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<SessionMintedV0>(FROM)
            .at::<sessions_proto::v1::SessionMinted>(CURRENT),
        rule: SESSION_MINTED,
    }
}

/// A snapshot written by the build that kept the session's undelivered
/// messages in `pending_messages` alone, as the current one reads it: the ids
/// it holds that `sent_messages` (which that build never wrote) does not are
/// the build's own. A snapshot is a stored shape with no stamp, so it is told
/// by its contents.
///
/// - A primary (no owner) was handed its messages only by its hook, which
///   recorded each delivery: what is still pending was never delivered, so it
///   is seeded into `unhanded` as a wake from the user, in the order sent, for
///   the next run to be handed once.
/// - A child's messages were consumed on its run's stream, which the session
///   cannot see: feeding them again would break at-most-once, so nothing is
///   seeded.
///
/// Either way the ids join `sent_messages`, so a message sent again records
/// nothing. Business logic reads only the current fields.
pub(crate) fn snapshot(state: &mut crate::SessionState) {
    let stored: Vec<String> = state
        .pending_messages
        .iter()
        .filter(|id| !state.sent_messages.contains(id))
        .cloned()
        .collect();
    for id in stored {
        if state.owner.is_none() {
            crate::wake::unhand(state, &id, crate::Delivery::Wake, None);
        }
        state.sent_messages.push(id);
    }
}

/// The page the pre-upgrade daemon recorded for a message sent as an inform
/// at `sequence`: the wire event with the retired delivery, as the old
/// schema wrote it. A fixture for the tests of what reads a stored stream.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_inform(sequence: u64, id: &str, text: &str) -> angzarr_embedded::v1::EventPage {
    use angzarr_embedded::v1::event_meta::Causation;
    use angzarr_embedded::v1::{event_page, CommandCause, EventMeta, EventPage, Uuid};
    let stored = MessageSentV0 {
        message_id: id.to_string(),
        delivery: INFORM,
        text: text.to_string(),
        sender: None,
        in_reply_to: None,
        run: 0,
        face: UNSPECIFIED_FACE,
        engine: String::new(),
        sender_turn: None,
        settled: false,
    };
    let command =
        Uuid::from_bytes([u8::try_from(sequence).unwrap_or(u8::MAX).saturating_add(1); 16]);
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(Any {
            type_url: <sessions_proto::v1::MessageSent as prost::Name>::type_url(),
            value: stored.encode_to_vec().into(),
        })),
        meta: Some(EventMeta {
            causation: Some(Causation::Command(CommandCause {
                command_id: Some(command.clone()),
                ..CommandCause::default()
            })),
            correlation_id: Some(command),
            recorded_at: Some(angzarr_embedded::Timestamp {
                seconds: 100 + i64::try_from(sequence).unwrap_or(0),
                nanos: 0,
            }),
            rules_version: env!("CARGO_PKG_VERSION").to_string(),
        }),
    }
}

#[cfg(test)]
#[path = "upcast.test.rs"]
mod tests;
