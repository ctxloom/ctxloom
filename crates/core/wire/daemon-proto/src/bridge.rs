//! The bridge between the daemon API's two packages: `ctxloom.v1`, whose
//! messages the core speaks, and `ctxloom.v2`, served beside it with the
//! names buf's STANDARD lint asks for (owner ruling 2026-12-05). A `v2`
//! message has the fields of its `v1` one (same numbers, same wire
//! types, same enum numbers: only names differ), so a message crosses as its
//! bytes. A response that holds the resource of a method as its one field is
//! lifted by that field. `build.rs` writes, from the two descriptor sets,
//! [`Lifts`] for every message of the v2 service and the tables of its methods
//! (`v2_unary!`, `v2_streaming!`); it refuses a v2 service that does not match
//! the v1 one, and the daemon's server and client generate their halves of the
//! bridge from those tables, so no use case is written twice.

use std::fmt;

use prost::Message;

/// A message that did not cross: its bytes did not read as the other
/// package's message, or a response came without the resource it holds.
#[derive(Debug)]
pub enum Lifted {
    /// The bytes did not read.
    Decode(prost::DecodeError),
    /// The named response message came without its resource.
    Unanswered(&'static str),
}

impl fmt::Display for Lifted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lifted::Decode(error) => {
                write!(f, "a message of the other package did not read: {error}")
            }
            Lifted::Unanswered(response) => write!(f, "{response} answered without its message"),
        }
    }
}

impl std::error::Error for Lifted {}

/// `message` as the message `B` of the other package: its bytes, read again.
pub fn lift<A: Message, B: Message + Default>(message: &A) -> Result<B, Lifted> {
    B::decode(message.encode_to_vec().as_slice()).map_err(Lifted::Decode)
}

/// A message of the second package, and the message of the first it is the
/// other form of (`V1`).
pub trait Lifts: Sized {
    /// The first package's message.
    type V1;
    /// This message from the first package's.
    fn from_v1(first: Self::V1) -> Result<Self, Lifted>;
    /// The first package's message from this one.
    fn into_v1(self) -> Result<Self::V1, Lifted>;
}

include!(concat!(env!("OUT_DIR"), "/bridge.rs"));

/// What a status's details carry, as googleapis defines `google.rpc.Status`.
#[cfg(any(feature = "server", feature = "client"))]
#[derive(Clone, PartialEq, Message)]
struct RpcStatus {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
    #[prost(message, repeated, tag = "3")]
    details: Vec<prost_types::Any>,
}

/// The name prefix of a typed refusal of each package, after the `/` of its
/// type URL (`/ctxloom.v1.DaemonHosting`, `type.googleapis.com/...`).
#[cfg(any(feature = "server", feature = "client"))]
const FIRST: &str = "ctxloom.v1.";
#[cfg(any(feature = "server", feature = "client"))]
const SECOND: &str = "ctxloom.v2.";

/// `status` with each typed refusal in its details named by `to`'s package
/// instead of `from`'s: a refusal is the same message in both.
#[cfg(any(feature = "server", feature = "client"))]
fn renamed(status: tonic::Status, from: &str, to: &str) -> tonic::Status {
    let Ok(mut details) = RpcStatus::decode(status.details()) else {
        return status;
    };
    if status.details().is_empty() {
        return status;
    }
    for any in &mut details.details {
        let Some((host, name)) = any.type_url.rsplit_once('/') else {
            continue;
        };
        if let Some(rest) = name.strip_prefix(from) {
            any.type_url = format!("{host}/{to}{rest}");
        }
    }
    tonic::Status::with_details_and_metadata(
        status.code(),
        status.message().to_string(),
        tonic::codegen::Bytes::from(details.encode_to_vec()),
        status.metadata().clone(),
    )
}

/// `status`, a refusal of the use case (named in `ctxloom.v1`), as a caller of
/// `ctxloom.v2` is answered.
#[cfg(any(feature = "server", feature = "client"))]
pub fn status_to_v2(status: tonic::Status) -> tonic::Status {
    renamed(status, FIRST, SECOND)
}

/// `status`, a refusal as a `ctxloom.v2` server said it, as the core reads it.
#[cfg(any(feature = "server", feature = "client"))]
pub fn status_to_v1(status: tonic::Status) -> tonic::Status {
    renamed(status, SECOND, FIRST)
}

#[cfg(test)]
#[path = "bridge.test.rs"]
mod tests;
