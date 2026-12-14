//! Transient systemd user scopes (see [`scope`]) and the settings that size
//! them or turn them off (see [`settings`]). The one crate that knows
//! `systemd-run`; the launchers and the daemon's spawn ask it for a command
//! already placed, and see no systemd argv.

pub mod scope;
pub mod settings;

#[cfg(any(test, feature = "test-support"))]
pub use scope::diagnostic_samples;
pub use scope::{Reach, Uncapped, EN_US};
