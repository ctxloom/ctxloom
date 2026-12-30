//! The runners' door of the daemon (events travel over the bus, everything else over gRPC; see Runs, "How it fits together").
//!
//! One local server for all runners, beside the person's door and with a key of its own: a key of the one opens nothing of the other. A key
//! belongs to one run and names its worker ([`RunKeys`]); a runner hears and says only what belongs to that worker. ctxloom's questions
//! ([`questions`]) and angzarr's served record ([`angzarr_services`]) stand behind the same judgement of who calls.

mod attach;
mod door;
mod error;
mod gate;
mod keys;
mod projectors;
mod records;
mod service;
mod session_gate;
mod to_runs;

pub use attach::{Attached, Detached};
pub use door::{
    angzarr_services, open, open_with, projector_service, DoorBuilder, RunnersDoor, CERT_LIFETIME,
};
pub use error::RunnerDoorError;
pub use gate::{RunGate, RunVerifier};
pub use keys::{RunCaller, RunKeys};
pub use records::{Entropy, RunDoorKeys};
pub use service::{questions, Questions, MAX_MESSAGE};
pub use session_gate::SessionGate;
pub use to_runs::{IsOver, ToRuns};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(RunnerDoorError::CannotMint {
            ext_err_txt: "the window is too long".into(),
        }),
        Box::new(RunnerDoorError::CannotServe {
            ext_err_txt: "address in use".into(),
        }),
        Box::new(RunnerDoorError::CannotStop {
            ext_err_txt: "the server ended without saying how".into(),
        }),
        Box::new(RunnerDoorError::CannotMakeKey {
            ext_err_txt: "no entropy".into(),
        }),
        Box::new(RunnerDoorError::UnknownProjector {
            name: "worker-list".into(),
        }),
        Box::new(RunnerDoorError::CannotWriteRecord {
            path: "/data/daemon/runners/a.1.door".into(),
            ext_err_txt: "no space left".into(),
        }),
    ]
}
