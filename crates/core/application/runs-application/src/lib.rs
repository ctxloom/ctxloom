//! The runs use cases (S5, in-process): what an agent may do to the core, and
//! only that.
//!
//! - [`Facts`]: the inbound fact port, narrow by construction (plan 4.2). The
//!   closed [`RunnerFact`] has no command in it; every
//!   variant addresses the caller's own run or session, and its `external_id` is derived from its
//!   cause (plan 4.3).
//! - [`Feeds`]: per-stream catch-up from a resume point, no cross-stream
//!   position anywhere (plan 6).
//! - [`Enqueuer`]: the run's enqueue, which mints no credential (owner
//!   ruling s4-Q3).
//!
//! On the host there is ONE principal, the user (slice 2, the separation
//! model): the runner's observations and the model's claims are provenances,
//! not permissions, and no token tells them apart. A decider role (S10, S14)
//! turns a claim into a transition. The gate is angzarr's `Gate`:
//! [`UserGate`], the user daemon's (the user bearer). The CLI run's own
//! listener and its `HookGate` are gone (slice 4 U7, owner ruling s4-Q3): a
//! hook delivers to the daemon.
//!
//! RED (S5, design-by-test): every body is a stub; the tests propose the
//! signatures and the behaviour.

mod capture;
mod diagnostic;
mod enqueue;
mod error;
mod facts;
mod feeds;
mod footprint;
mod gate;
mod hold;
mod holder_gate;
mod hook_commands;
mod identity;
mod launch_sealing;
#[cfg(any(test, feature = "test-support"))]
mod memory_records;
mod outputs;
mod run_gate;
mod stamp;
mod store_records;
mod user_gate;

pub use capture::{
    capture_fact_urls, delivery_budget, no_such_session, observe, Attempt, Capture, Observation,
    Report,
};
pub use diagnostic::{diagnosis_of_cause, run_diagnostic};
pub use enqueue::{
    disabled_home_writes, CredentialEvidence, EnqueueError, EnqueueRequest, Enqueued, Enqueuer,
    Evidence,
};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{AppError, EN_US};
pub use facts::{
    clear_fed_book, clear_handed_book, credential_book, feed_refused_book, held_lost_book,
    interrupt_observed_book, launch_failed_book, lease_book, lease_lapsed_book, lease_taken_book,
    outage_back_book, outage_warn_book, runner_fact_urls, turn_fed_book, turn_fed_book_attempt,
    turn_refed_book, Fact, Facts, Recorded, RunnerFact,
};
pub use feeds::{Cursor, Feeds, Follow};
pub use footprint::{
    covers, footprint_for, home_mount, judge, normalised, DenialClass, Denied, DistillTarget,
    FootprintEvidence, HomeMount, HomeWrite, DISTILL_TARGET, HOME_WRITE_SET,
};
pub use gate::owns;
/// A domain message's type URL: the form a run's allowed facts are listed in.
pub use gate::url as message_url;
pub use hold::{
    command_flushes, Flush, FlushSignal, HoldReport, Holding, HookClock, Kept, Left, NotHeld,
    Outcome, RunReport, Serving, SessionFlush, Why, TAKE_ROUNDS,
};
pub use holder_gate::ACTING_FOR_METADATA;
pub use holder_gate::{
    site_allowlist, station_attach_url, user_allowlist_recut, ActingFor, ActingRefused, Fronting,
    Holder, HolderGate, HolderPrincipal, HolderRecord, HolderRecords, RunPrincipal, SiteKind,
    SitePrincipal, Station,
};
pub use hook_commands::{EdgeCommands, EdgeFailure};
pub use identity::{Identity, Role};
pub use launch_sealing::LaunchSealing;
#[cfg(any(test, feature = "test-support"))]
pub use memory_records::MemoryRunRecords;
/// The edge port the listener serves the kernel through, for the driving adapter
/// that holds one without depending on the ports.
pub use outputs::{
    beside, harp_segment, source as output_source, HarpNotASegment, OwnerPlace,
    Source as OutputSource,
};
pub use run_gate::{
    run_allowlist, run_request_id, ChildEvidence, ChildPlans, Issued, RunFacts, RunGate, RunRecord,
    RunRecords, Runner,
};
pub use run_ports::Edge;
pub use stamp::stamped;
pub use store_records::StoreRunRecords;
pub use user_gate::{user_allowlist, ChildOutputs, DelegationLimits, User, UserGate};

#[cfg(test)]
#[path = "fakes.test.rs"]
mod fakes;
