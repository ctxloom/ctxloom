//! The port a hook process delivers a fact
//! book through. One method, no transport: the in-process `Edge` is one
//! implementation, a gRPC client of `CommandHandlerCoordinatorService.Handle`
//! (a `CommandBook` whose page body is a `Fact` carrying
//! `origin.external_id`) is another, and neither changes the caller.
//!
//! Invariant: delivery never panics and never blocks past `within`; every way
//! it can go wrong is a [`Delivery`] value.

use std::time::Duration;

use angzarr_embedded::v1::CommandBook;
use daemon_proto::google::protobuf::Any;
use daemon_proto::Packages;

use crate::held::HeldCommand;

/// What became of one delivered fact book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The handler recorded it.
    Applied,
    /// The handler had it already (same `origin.external_id`).
    Duplicate,
    /// The handler dead-lettered it: final, a retry would be parked again.
    Parked,
    /// Nobody answered (no listener, connection refused, no credential).
    Unavailable { detail: String },
    /// Nobody answered within the deadline.
    TimedOut,
    /// The admission gate or the handler refused it: final.
    Refused { detail: String },
    /// The daemon cannot take what the sender offers, now or ever: its
    /// typed refusal (`ClientRevisionUnliftable`, `ClientRevisionUnoffered`),
    /// final like [`Delivery::Refused`], carried whole so that its code and
    /// args reach the edge that says it.
    Unaccepted { refusal: Any },
    /// The daemon has no record of the session it is addressed to (its
    /// stream holds no session: never minted, or destroyed), so it was
    /// recorded nowhere: final (s4-Q14, H3 follow-up). Answered under the
    /// reason key [`NO_SUCH_SESSION`].
    NoSuchSession,
}

/// The reason key a capture fact addressed to a session the daemon has no
/// record of is answered with: the full name of the typed answer
/// `ctxloom.sessions.v1.FactSessionUnknown` (capture.proto).
pub const NO_SUCH_SESSION: &str = "ctxloom.sessions.v1.FactSessionUnknown";

impl Delivery {
    /// Whether nothing more can come of delivering this book again: the
    /// handler has it, or has finally refused or parked it. `Unavailable` and
    /// `TimedOut` are not settled (a later delivery may succeed).
    pub fn settled(&self) -> bool {
        !matches!(self, Delivery::Unavailable { .. } | Delivery::TimedOut)
    }
}

/// Where a hook process sends the facts it observed.
pub trait FactSink {
    /// Deliver `book` (a fact), waiting at most `within` for the answer,
    /// presenting `offer`, the `ctxloom-api` packages a held fact was
    /// written under; none presents the sink's own (a fact delivered live,
    /// or held before offers were recorded).
    fn deliver(&self, book: CommandBook, offer: Option<&Packages>, within: Duration) -> Delivery;
}

/// Where a process sends the keyed commands it held (the outbox's second
/// kind of record, beside the facts): the port a flush delivers a
/// [`HeldCommand`] through, so a command and a fact held for one session
/// reach it in the order they were held.
///
/// The answer is a [`Delivery`] as a fact's is, read for a command:
/// `Applied` the daemon took it; `Duplicate` it had it already (the key), so
/// the command is settled; `Refused` the domain (or the admission gate)
/// refused it, final, carrying the refusal's words; `Unavailable` and
/// `TimedOut` nobody settled it, so it stays held.
pub trait CommandSink {
    /// Deliver `command` under its key, waiting at most `within`.
    fn deliver_command(&self, command: &HeldCommand, within: Duration) -> Delivery;
}

#[cfg(test)]
#[path = "sink.test.rs"]
mod tests;
