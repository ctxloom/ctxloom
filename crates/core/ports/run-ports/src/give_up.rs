//! The supervisor's give-up record: why `daemon supervise` stopped trying,
//! for which build, and when. Written when a supervisor ends on a crash loop
//! or a first server that never served, and read by every client that would
//! start a daemon, so that no client starts the same build into the same
//! failure again, nor re-runs the start-up sweep and adoption against live
//! sessions each time. A record of another build is stale (a new install may
//! have fixed the cause); `ctxloom daemon start` clears it.
//!
//! The file is one `ctxloom.v1.GiveUp` in protobuf's binary encoding behind
//! a tidemark `format`, as the discovery file is (`proto/ctxloom/daemon/giveup/v1/give_up.proto`).

use std::sync::OnceLock;

use daemon_proto::giveup::v1::GiveUp as Wire;
use prost::Message;
use tidemark::{Registry, Version};
use tidemark_prost::Decoders;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// The file's own format (`GiveUp.format`).
pub const GIVE_UP_FORMAT: Version = 1;

/// Why a supervisor gave up, for which build, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveUp {
    /// The full versionator stamp of the build whose supervisor gave up.
    pub stamp: String,
    /// When, in whole seconds since the Unix epoch.
    pub at_unix_seconds: i64,
    /// Why, as the supervisor's log says it.
    pub why: String,
}

impl GiveUp {
    /// The file's bytes: one `ctxloom.v1.GiveUp`.
    pub fn encode(&self) -> Vec<u8> {
        Wire {
            format: GIVE_UP_FORMAT,
            stamp: self.stamp.clone(),
            at_unix_seconds: self.at_unix_seconds,
            why: self.why.clone(),
        }
        .encode_to_vec()
    }

    /// The record `bytes` hold; none when they hold none: not the message, a
    /// format this build does not read, or no stamp. A record that is none
    /// to this build is no refusal of it.
    pub fn decode(bytes: &[u8]) -> Option<GiveUp> {
        if bytes.is_empty() {
            return None;
        }
        let stamped = Wire::decode(bytes).ok()?.format;
        let (registry, decoders) = registry();
        let wire = tidemark_prost::load(registry, decoders, bytes, stamped)
            .ok()?
            .object;
        match wire.stamp.is_empty() {
            true => None,
            false => Some(GiveUp {
                stamp: wire.stamp,
                at_unix_seconds: wire.at_unix_seconds,
                why: wire.why,
            }),
        }
    }

    /// When, as a person reads it (RFC 3339, UTC); the seconds as a number
    /// when they are no instant.
    pub fn at_text(&self) -> String {
        OffsetDateTime::from_unix_timestamp(self.at_unix_seconds)
            .ok()
            .and_then(|at| at.format(&Rfc3339).ok())
            .unwrap_or_else(|| self.at_unix_seconds.to_string())
    }
}

/// The file's versions: one exists (1); a step is added beside it when the
/// message changes.
fn registry() -> &'static (Registry<Wire>, Decoders) {
    static REGISTRY: OnceLock<(Registry<Wire>, Decoders)> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        (
            Registry::builder(GIVE_UP_FORMAT, GIVE_UP_FORMAT)
                .build()
                .unwrap_or_else(|e| panic!("the GiveUp versions do not chain: {e}")),
            Decoders::new().at::<Wire>(GIVE_UP_FORMAT),
        )
    })
}

#[cfg(test)]
#[path = "give_up.test.rs"]
mod tests;
