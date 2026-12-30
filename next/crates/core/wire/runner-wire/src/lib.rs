//! What a runner asks its daemon and what the daemon answers: ctxloom's own request and answer, one call of the runners' door of the
//! daemon (gRPC, `RunnerDoor.Ask`), beside angzarr's facts and reads on the same door.
//!
//! Everything here is a type or a rule; the runner's end is `runner-wire-grpc`, the daemon's is `runner-door`. The two sides are traits:
//! [`RunnerAsks`] is what the runner uses, [`DaemonAnswers`] is what the daemon is. A change is asked under the call's id,
//! which the daemon makes the command's id, so that a repeat changes nothing twice.
//!
//! **What happens when** (the adapters keep these promises; this crate holds the types that say them):
//! - *No answer.* The asker waits [`ANSWER_WITHIN`] and says [`AskError::NoAnswer`]; with no daemon to be found at the record of its
//!   run's door it says [`AskError::DaemonAway`] at once. Nothing is given up: it repeats the request under the same call id.
//! - *A late answer.* One that comes after the asker gave up is dropped. The repeat gets the same answer, since the
//!   daemon's side recognises the call id and does not do the work twice.
//! - *Who asks* is the worker that the run's key names, whatever the request says; a request that names another worker is refused.
//! - *A message above [`MAX_MESSAGE`]* is refused at the asker, with nothing cut; a text is held to [`limits`] before that.
//! - *An unequal protocol* is refused by the daemon without being served ([`Refusal::ProtocolUnequal`]), and an answer
//!   whose protocol is not the asker's is refused by the asker, so that neither side acts on words it may misread.

#[cfg(feature = "carry")]
mod carry;
mod door_record;
mod error;
pub mod limits;
mod refusal;
mod side;

#[cfg(feature = "carry")]
pub use carry::{Carrying, CHUNK};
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

/// The header by which a call of the projectors' service says which of the daemon's projectors it is for: the request of angzarr's
/// `ProjectorService` names none. The door routes by it, and a name it does not know is refused.
pub const PROJECTOR_HEADER: &str = "x-ctxloom-projector";

/// The most a message of the runners' door may be, either way: the order to a run holds its guidance whole, and a turn's text crosses whole.
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// How long an asker waits for an answer. [inferred] Half a minute: the daemon's own calls are given up at the same time.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);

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
