//! What is read of the library domain's stored events: the rules that make
//! an event written in an old shape the current one, at read time, for every
//! reader (the aggregate's load, each projector, each policy). The store is
//! never rewritten.
//!
//! Each stored event type that ever changed shape is a tidemark registry over
//! protobuf bytes: one frozen type per old version, one forward step to the
//! next. A rule may not take a current type (angzarr's spec 14.155), so the
//! frozen type has a name of its own in a frozen package,
//! `ctxloom.library.v0.<Type>` (`proto/ctxloom/library/v0`), and the rule takes
//! that name and answers the current `ctxloom.library.v1` type. The same
//! adapter shape as the sessions domain's (`sessions: upcast`).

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

/// The frozen type the rule takes, and the current one it answers.
const TREE_OBSERVED_V0: &str = "ctxloom.library.v0.TreeObserved";
const TREE_OBSERVED: &str = "ctxloom.library.v1.TreeObserved";

/// The frozen shape, generated from `ctxloom.library.v0`: a frozen version never changes.
use library_domain_proto::v0::TreeObserved as TreeObservedV0;

/// What a forward step answers: the current type, wrapped. A step is a `From` of the
/// frozen type, and neither type is this crate's, so the impl is on the wrapper.
struct Recast<T>(T);

/// A stored event type's registry, with what loads a payload through it.
struct Versions<C> {
    registry: Registry<Recast<C>>,
    decoders: Decoders,
    rule: &'static str,
}

impl<C: StdAny + Message + Default + prost::Name> Versions<C> {
    /// `stored`, a payload of the frozen type, as the current type, as BYTES: the
    /// payload every reader is handed (the aggregate's load, an outbox, a gRPC
    /// stream, a dump, a remote runner) is the current event's own encoding, under
    /// the current type's name. What the frozen type held that the current one no
    /// longer names (a removed field's bytes) is therefore gone from it. The
    /// store itself is never rewritten.
    fn recast(&self, stored: &Any) -> Result<Any, UpcastError> {
        let migrated = tidemark_prost::load(&self.registry, &self.decoders, &stored.value, FROM)
            .map_err(|error| UpcastError::Rule {
                source: self.rule.to_string(),
                error: Report::of(&error),
            })?;
        // The event the current build writes: what version 0 held beyond it is gone.
        let current = tidemark_prost::encode(&migrated.object.0);
        Ok(Any {
            type_url: C::type_url(),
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
        TREE_OBSERVED_V0,
        &[TREE_OBSERVED],
        move |stored| observed.recast(stored),
    )
}

/// 0 to 1: the ids are what the stream holds; the bytes and the sealed
/// secrets are dropped (the file is the version control's to give).
impl From<TreeObservedV0> for Recast<wire::TreeObserved> {
    fn from(old: TreeObservedV0) -> Self {
        Recast(wire::TreeObserved {
            name: old.name,
            external: old.external,
            intended: old.intended,
            changes: old.changes,
            dirty_after: old.dirty_after,
            tree_after: old.tree_after,
            baseline: old.baseline,
        })
    }
}

fn tree_observed() -> Versions<wire::TreeObserved> {
    Versions {
        registry: Registry::builder(FROM, CURRENT)
            .forward::<TreeObservedV0, Recast<wire::TreeObserved>>(FROM)
            .build()
            .unwrap_or_else(|e| panic!("the TreeObserved versions do not chain: {e}")),
        decoders: Decoders::new().at::<TreeObservedV0>(FROM),
        rule: TREE_OBSERVED_V0,
    }
}

/// The page the daemon recorded before D-ids-only (under the frozen type name
/// `ctxloom.library.v0.TreeObserved`) for an observation of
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
    use library_domain_proto::v0::{FileContent as FileContentV0, SealedField as SealedFieldV0};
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
            type_url: <TreeObservedV0 as prost::Name>::type_url(),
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
