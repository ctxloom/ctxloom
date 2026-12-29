//! What a runner asks its daemon and what the daemon answers: ctxloom's own request and answer on the one NATS connection,
//! the second of the two ways between them (the first is angzarr's commands and facts).
//!
//! Everything here is a type or a rule; the NATS adapter is `runner-wire-nats`. The two sides are traits:
//! [`RunnerAsks`] is what the runner uses, [`DaemonAnswers`] is what the daemon is. A change is asked under the call's id,
//! which the daemon makes the command's id, so that a repeat changes nothing twice.
//!
//! **What happens when** (the adapter keeps these promises; this crate holds the types that say them):
//! - *No answer.* The asker waits [`ANSWER_WITHIN`] and says [`AskError::NoAnswer`]; with nobody serving the subject at
//!   all it says [`AskError::DaemonAway`] at once. Nothing is given up: it repeats the request under the same call id.
//! - *A late answer.* One that comes after the asker gave up is dropped. The repeat gets the same answer, since the
//!   daemon's side recognises the call id and does not do the work twice.
//! - *A doubled request.* The same worker and call id answers once and is answered the same: a request in flight is shared.
//! - *An answer above the server's limit* (guidance can be long) is sent in chunks and put together again by the asker
//!   ([`frame`]); nothing is cut. A *request* above the limit is refused at the asker with [`AskError::TooLarge`].
//! - *An unequal protocol* is refused by the daemon without being served ([`Refusal::ProtocolUnequal`]), and an answer
//!   whose protocol is not the asker's is refused by the asker, so that neither side acts on words it may misread.

mod door_record;
mod error;
pub mod frame;
pub mod limits;
mod refusal;
mod side;

pub use door_record::DoorRecord;
pub use error::AskError;
pub use refusal::{Advice, Refusal};
pub use side::{
    answer, expect, outcome_of, request, DaemonAnswers, Direct, RunnerAsks, ToStart, Who,
};

/// The generated messages of `wire.proto`.
#[allow(clippy::all, clippy::pedantic, clippy::nursery)] // generated code
pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.runner.v1.rs"));
}

use std::time::Duration;

/// The version of this request and answer. The runner puts it in every request, the daemon in every answer and in its notice.
pub const PROTOCOL: u32 = 1;

/// The version that this process speaks: [`PROTOCOL`], always, in the program that a person gets. Only a build with `test-support`
/// can be told another ([`speak`]), so that a test can put a daemon of another version beside a runner of this one.
pub fn spoken() -> u32 {
    #[cfg(feature = "test-support")]
    {
        SPOKEN.load(std::sync::atomic::Ordering::SeqCst)
    }
    #[cfg(not(feature = "test-support"))]
    {
        PROTOCOL
    }
}

#[cfg(feature = "test-support")]
static SPOKEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(PROTOCOL);

/// Makes this process speak `version`. Behind the `test-support` feature alone: the program that a person gets has no such call.
#[cfg(feature = "test-support")]
pub fn speak(version: u32) {
    SPOKEN.store(version, std::sync::atomic::Ordering::SeqCst);
}

/// Whether a runner that speaks `runner` and a daemon that speaks `daemon` can go on together. [inferred] Only the same version:
/// no version of this program reads another's words.
pub fn compatible(runner: u32, daemon: u32) -> bool {
    runner == daemon
}

/// The most a message of the runners' door may be, either way: the order to a run holds its guidance whole, and a turn's text crosses whole.
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// The subject that the daemon serves requests on. Every runner asks here, naming its worker in the request.
pub const ASK_SUBJECT: &str = "ctxloom.next.daemon.ask";

/// The subject of the daemon's notice "I serve, protocol N".
pub const NOTICE_SUBJECT: &str = "ctxloom.next.daemon.serving";

/// How long an asker waits for an answer. [inferred] Half a minute: the daemon's own calls are given up at the same time.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// NATS's default limit of a message, which the server of this machine keeps (it sets none of its own).
pub const DEFAULT_MAX_PAYLOAD: usize = 1024 * 1024;

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples: Vec<Box<dyn coded_diagnostic::Diagnostic>> = Vec::new();
    for refusal in Refusal::samples() {
        samples.push(Box::new(refusal));
    }
    for advice in Advice::samples() {
        samples.push(Box::new(advice));
    }
    for error in AskError::samples() {
        samples.push(Box::new(error));
    }
    samples
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
