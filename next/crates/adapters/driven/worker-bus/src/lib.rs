//! The NATS process of a machine, seen from the supervisor and from its clients.
//!
//! - The one key that the daemon and the runners share, made at the first start, written and read in one place
//!   ([`key`]) behind [`Keys`], so that a key for each runner can come later.
//! - The config of a server that listens on the loopback only, keeps JetStream in the data directory and asks its clients
//!   often enough ([`Pings`]) that a frozen one is dropped within a minute. A runner that is stopped by a signal matters
//!   here: it answers nothing, and its place on the bus must be freed.
//! - A missing, unusable, other or altered `nats-server` is named in the error ([`BusError`]), with what to do; the pin
//!   judges it (`broker-pin`), [`Expected`] says what it must be.
//!
//! The process itself is the supervisor's to start and keep: [`Bus::prepare`] gives it what to start.

mod bus;
mod client;
mod config;
mod error;
mod key;

pub use bus::{endpoint_in, Bus, Expected, Launch};
pub use client::{answers, client_options};
pub use config::{Config, Pings};
pub use error::BusError;
pub use key::{os_entropy, Entropy, KeyFile, Keys};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(BusError::BinaryMissing { path: "/x".into() }),
        Box::new(BusError::BinaryUnusable {
            path: "/x".into(),
            ext_err_txt: "denied".into(),
        }),
        Box::new(BusError::BinaryVersion {
            path: "/x".into(),
            found: "v1.0.0".into(),
            expected: "v2.0.0".into(),
        }),
        Box::new(BusError::BinaryAltered {
            path: "/x".into(),
            found: "aa".into(),
            expected: "bb".into(),
        }),
        Box::new(BusError::KeyExposed {
            path: "/k".into(),
            mode: "644".into(),
        }),
        Box::new(BusError::KeyUnusable {
            path: "/k".into(),
            ext_err_txt: "denied".into(),
        }),
        Box::new(BusError::Files {
            what: "its config".into(),
            ext_err_txt: "denied".into(),
        }),
    ]
}
