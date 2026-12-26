//! The ports of the run core (S5): the credential [`Token`] and its
//! [`TokenDigest`] (D29), the [`TokenSource`] that mints one, the [`Edge`] the
//! core is served through (the exposure seam, `App::serve_in`, as a port), and
//! the run launch ports (step 1b-i): [`RunnerLauncher`], [`Engine`] and
//! [`SessionRecords`]; and the child-engine port (D15, D23): [`ChildEngine`],
//! a long-lived child conversed with through its [`ChildControl`].
//!
//! `Arrival` and `Unserved` are this crate's own, not angzarr-embedded-host's:
//! the host brings a gRPC stack and process supervision, which the core must
//! not link. The driven adapter `embedded-edge` converts (review question 6).

mod bind;
mod closed;
mod discovery;
mod edge;
mod git;
mod give_up;
mod harps;
mod held;
mod infrastructure;
mod lease;
mod login;
mod records;
mod sealing;
mod session_hold;
mod sink;
mod tls;
mod user_files;

pub use bind::BindPlan;
pub use closed::{is_closed, since_closed};
pub use discovery::{
    DaemonExtra, Discovery, DiscoveryError, DAEMON_CERT_LIFETIME_SECONDS, DAEMON_DIR,
    DAEMON_LOCK_FILE, DISCOVERY_FILE, DISCOVERY_FORMAT,
};
pub use edge::{delivery_of, widen, Arrival, Book, Edge, Input, SyncAnswered, Unserved};
pub use git::{git_config, GitUser, GIT_CONFIG_FILE};
pub use give_up::{GiveUp, GIVE_UP_FORMAT};
pub use harps::SessionHarps;
pub use held::{
    up_to_date, Batch, Bound, Fate, GapWhy, Held, HeldBody, HeldCommand, HeldEntry, HeldFact,
    HeldFacts, HeldGap, HoldError, HoldSummary, Settle, Settled, APPEND_WAIT, GAP_SLACK, HELD_DIR,
    HOME_BOUND, SESSION_BOUND,
};
pub use infrastructure::{is_mendable, Code, Infrastructure, CANCELLED, DIAGNOSED};
pub use lease::{
    lease_seconds, renew_every, LEASE_SECONDS, RENEWALS_PER_LEASE, TEST_LEASE_VARIABLE,
};
pub use login::{LinkState, LoginLinks};
pub use records::{check_rel, RecordsError, SessionRecords};
#[cfg(any(test, feature = "test-support"))]
pub use sealing::TestSealing;
pub use sealing::{
    KeyInfo, KeySet, ProjectEvidence, ProjectFacts, ProjectSecrets, Sealer, Sealing, SealingError,
};
pub use session_hold::{HeldLock, LockError, SessionHeld, SessionLock};
pub use sink::{CommandSink, Delivery, FactSink, NO_SUCH_SESSION};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);
pub use user_files::{SettingsFile, SettingsFileKind, SettingsFiles};

// The modules that name no angzarr live in `engine-ports`, which a runner built beside angzarr reuses; they are re-exported here, so no caller of this crate changes.
pub use engine_ports::*;
pub use tls::CertNames;

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples = held::diagnostic_samples();
    samples.extend(sealing::diagnostic_samples());
    samples.extend(engine_ports::diagnostic_samples());
    samples.push(Box::new(RecordsError::BadPath {
        rel: "..".to_string(),
    }));
    samples.push(Box::new(RecordsError::Io {
        harp: "h".to_string(),
        rel: "r".to_string(),
        ext_err_txt: "denied".to_string(),
    }));
    samples
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
