//! Serves the agent's gRPC service on loopback, one key for each run.
//!
//! One [`RunningDoor`] is one run's: its own certificate, its own key, its own [`DoorKeeper`].
//! The key is checked on every method before anything of the call is read (`local-serve`'s gate:
//! a missing, a malformed, a wrong or another run's key all get the same bare `UNAUTHENTICATED`),
//! and what the call says of who calls is nothing, because the proto has no field for it.
//!
//! The standard `grpc.health.v1` service is beside the agent's, open to a caller with no key, as in
//! every local server; it says only that the door serves.
//!
//! Reflection: ctxloom serves none today (no crate in the repository registers it), and a new
//! outside library for it is not taken here. What the door speaks is read from the compiled
//! descriptor by `door_proto::calls_offered`, which is the descriptor itself, decoded, and not a
//! service of its own. [inferred]

mod door;
mod error;
mod person;
mod running;
mod session;
mod worker;

pub use error::DoorGrpcError;
pub use person::{person_door, refused, PersonService};
pub use running::{open, DoorSetup, RunningDoor, CERT_LIFETIME, REQUEST_TIMEOUT};
pub use session::{session_door, SessionService};
pub use worker::{worker_door, WorkerService};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    use error::BadCall;
    vec![
        Box::new(DoorGrpcError::CannotMint {
            ext_err_txt: "the window is too long".into(),
        }),
        Box::new(DoorGrpcError::CannotServe {
            ext_err_txt: "address in use".into(),
        }),
        Box::new(DoorGrpcError::CannotStop {
            ext_err_txt: "the server ended without saying how".into(),
        }),
        Box::new(DoorGrpcError::CannotWriteRecord {
            path: "/run/door".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(BadCall::MissingCallId),
        Box::new(BadCall::MissingField { field: "event" }),
        Box::new(BadCall::UnknownWay { value: 9 }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
