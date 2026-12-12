//! The daemon API's shared vocabulary (owner ruling 2026-11-27, plan
//! backend-below-frontend step 7): what the daemon's server (`daemon-api`) and
//! the client half (`daemon-api-client`) both speak, so neither depends on the
//! other.
//!
//! - [`ApiError`], [`ApiRefusal`]: a refusal is a typed refusal message and the
//!   gRPC code its `(refusal_status)` declares (S11), the daemon's own or a
//!   domain's;
//! - [`rejection_of`]: a typed refusal a client was answered with, as the
//!   diagnostic a person is told ([`Rejection`], [`ApiRejection`],
//!   [`RemovalRejection`]); [`setup_error`], [`deps_error`] and
//!   [`library_refusal`] are the same mapping's other direction;
//! - [`launch`]: the one launch (T10, `run_ports::Launch`) to the wire
//!   (`ctxloom.v1.Launch`) and back.
//!
//! Its diagnostics are `daemon-api-contract-*`.

pub mod launch;
mod library_refusals;
mod project_refusal;
mod refusal;
mod revision;
mod write_request;

pub use project_refusal::ProjectRefusal;
pub use refusal::{
    app_error, deps_error, library_refusal, notice_report, rejection_of, rejection_of_parts,
    setup_error, ApiError, ApiRefusal, ApiRejection, Rejection, RemovalRejection,
};
pub use revision::{
    accepts, negotiate, negotiate_call, offer, runner_offer, runner_reads, Agreed, RunnerOfferRead,
    RUNNER_FAMILY,
};
pub use write_request::LibraryWriteRequest;

/// How long a draining daemon waits for a busy child, steered to end its
/// turn, before it hands the child over anyway, its turn in flight cut
/// (owner ruling OD-54: five minutes).
pub const HAND_OVER_PERIOD: std::time::Duration = std::time::Duration::from_secs(300);

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every diagnostic of the crate, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    refusal::samples()
}

/// The read model a trust command's answer is projected by.
pub const TRUST_INDEX: &str = "trust-index";

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
