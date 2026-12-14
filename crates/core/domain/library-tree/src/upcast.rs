//! What is read of the library domain's stored events: the rules that make
//! an event written in an old shape the current one, at read time, for every
//! reader (the aggregate's load, each projector, each policy). The store is
//! never rewritten.
//!
//! Each stored event type that ever changed shape is a tidemark registry over
//! protobuf bytes: one frozen type per old version, one forward step to the
//! next, and a detector that tells a payload's version from its bytes. The
//! same adapter shape as the sessions domain's (`sessions: upcast`).

use std::any::Any as StdAny;

use angzarr_embedded::{Any, UpcastError, Upcaster};
use coded_diagnostic::Report;
use library_domain_proto::v1 as wire;
use prost::Message;
use tidemark::Registry;
use tidemark_prost::Decoders;

use crate::LIBRARY_DOMAIN;

/// The version of every stored library payload: no stamp is carried, so
/// every payload is version 0.
const FROM: u32 = tidemark::UNSTAMPED;
/// The version this build writes.
const CURRENT: u32 = 1;

const TREE_OBSERVED: &str = "ctxloom.library.v1.TreeObserved";

/// A stored event type's registry, with what loads a payload through it.
struct Versions<C> {
    registry: Registry<C>,
    decoders: Decoders,
    rule: &'static str,
}

impl<C: StdAny + Message + Default> Versions<C> {
    /// `stored` as the current version, as BYTES: the payload every reader is
    /// handed (the aggregate's load, an outbox, a gRPC stream, a dump, a
    /// remote runner) is the current event's own encoding. A payload that
    /// holds what the current version no longer names (a removed field's
    /// bytes, which a decode alone drops without trace) therefore differs from
    /// the encoding of what it migrates to, and is handed on as that
    /// encoding; one that holds nothing of the kind is the very bytes stored.
    /// The store itself is never rewritten.
    fn recast(&self, stored: &Any) -> Result<Any, UpcastError> {
        let migrated = tidemark_prost::load(&self.registry, &self.decoders, &stored.value, FROM)
            .map_err(|error| UpcastError::Rule {
                source: self.rule.to_string(),
                error: Report::of(&error),
            })?;
        let current = tidemark_prost::encode(&migrated.object);
        if current == stored.value.as_ref() {
            return Ok(stored.clone());
        }
        Ok(Any {
            type_url: stored.type_url.clone(),
            value: current.into(),
        })
    }
}

/// The library domain's upcaster, with every rule the domain has: the one
/// constructor every registry of the domain uses, so no reader of a stored
/// library stream sees an old shape.
pub fn library_upcaster() -> Upcaster {
    let observed = tree_observed();
    Upcaster::new("library-upcaster", LIBRARY_DOMAIN).on_event(
        TREE_OBSERVED,
        &[TREE_OBSERVED],
        move |stored| observed.recast(stored),
    )
}

/// A file's bytes as `TreeObserved` version 0 recorded them (D-ids-only
/// removed them). A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct FileContentV0 {
    #[prost(string, tag = "1")]
    path: String,
    #[prost(string, tag = "2")]
    content_id: String,
    #[prost(bytes = "vec", tag = "3")]
    content: Vec<u8>,
    #[prost(message, repeated, tag = "4")]
    sealed_fields: Vec<SealedFieldV0>,
}

/// A sealed secret's document path and its sealed bytes, as version 0 held
/// them. A frozen version never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct SealedFieldV0 {
    #[prost(string, tag = "1")]
    document_path: String,
    #[prost(bytes = "vec", tag = "2")]
    sealed: Vec<u8>,
}

/// `TreeObserved` version 0: everything written before the stream held ids
/// only, with the bytes of each changed file in field 9. A frozen version
/// never changes.
#[derive(Clone, PartialEq, prost::Message)]
struct TreeObservedV0 {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, optional, tag = "2")]
    external: Option<wire::External>,
    #[prost(string, optional, tag = "3")]
    intended: Option<String>,
    #[prost(message, repeated, tag = "4")]
    changes: Vec<wire::Change>,
    #[prost(message, repeated, tag = "5")]
    dirty_after: Vec<wire::DirtyPath>,
    #[prost(string, tag = "6")]
    tree_after: String,
    #[prost(bool, tag = "7")]
    baseline: bool,
    #[prost(message, repeated, tag = "9")]
    contents: Vec<FileContentV0>,
}

/// 0 to 1: the ids are what the stream holds; the bytes and the sealed
/// secrets are dropped (the file is the version control's to give).
impl From<TreeObservedV0> for wire::TreeObserved {
    fn from(old: TreeObservedV0) -> Self {
        Self {
            name: old.name,
            external: old.external,
            intended: old.intended,
            changes: old.changes,
            dirty_after: old.dirty_after,
            tree_after: old.tree_after,
            baseline: old.baseline,
        }
    }
}

fn tree_observed() -> Versions<wire::TreeObserved> {
    Versions {
        registry: Registry::builder(FROM, CURRENT)
            .forward::<TreeObservedV0, wire::TreeObserved>(FROM)
            .build()
            .unwrap_or_else(|e| panic!("the TreeObserved versions do not chain: {e}")),
        decoders: Decoders::new()
            .at::<TreeObservedV0>(FROM)
            .at::<wire::TreeObserved>(CURRENT),
        rule: TREE_OBSERVED,
    }
}

/// The page the daemon recorded before D-ids-only for an observation of
/// `tree` that added `path` at `content_id`, the file's `bytes` among it
/// (empty: none recorded). A fixture for the tests of what reads a stored
/// stream.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_with_bytes(
    sequence: u64,
    tree: &str,
    path: &str,
    content_id: &str,
    bytes: &[u8],
) -> angzarr_embedded::v1::EventPage {
    use angzarr_embedded::v1::event_meta::Causation;
    use angzarr_embedded::v1::{event_page, CommandCause, EventMeta, EventPage, Uuid};
    let stored = TreeObservedV0 {
        name: tree.to_string(),
        external: Some(wire::External::default()),
        intended: None,
        changes: vec![wire::Change {
            path: path.to_string(),
            status: wire::ChangeStatus::Added.into(),
            from_oid: String::new(),
            to_oid: content_id.to_string(),
            from_path: String::new(),
        }],
        dirty_after: vec![wire::DirtyPath {
            path: path.to_string(),
            oid: content_id.to_string(),
        }],
        tree_after: String::new(),
        baseline: true,
        contents: if bytes.is_empty() {
            Vec::new()
        } else {
            vec![FileContentV0 {
                path: path.to_string(),
                content_id: content_id.to_string(),
                content: bytes.to_vec(),
                sealed_fields: vec![SealedFieldV0 {
                    document_path: "headers.Authorization".to_string(),
                    sealed: b"sealed".to_vec(),
                }],
            }]
        },
    };
    let command =
        Uuid::from_bytes([u8::try_from(sequence).unwrap_or(u8::MAX).saturating_add(1); 16]);
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(Any {
            type_url: <wire::TreeObserved as prost::Name>::type_url(),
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
