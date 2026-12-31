//! This machine: where everything lies (`places`), the lock that says a runner lives (`lock`), the folder
//! Claude gets as its home (`home`), a process that outlives its starter (`spawn`) and the real clock
//! (`clock`). Later units add the `nats-server` process and the ending of a leftover agent.
//!
//! All files go through the file-system seam and the environment is read from a snapshot, as everywhere.

pub mod aside;
mod clock;
mod ending;
mod error;
mod home;
mod lock;
mod places;
mod spawn;

pub use clock::SystemClock;
pub use ending::{HostEnding, Pinned, VERIFIED as ENDING_VERIFIED};
pub use error::HostError;
pub use home::{Login, Made, WorkerHomes};
pub use lock::FileLocks;
pub use places::{KeptFiles, Places, DATA_DIR_VARIABLE, DEFAULT_DIR};
pub use spawn::{InPlace, Placed, Placement, RunnerSpawner, Spawned};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the program's catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(HostError::NoDataDir),
        Box::new(HostError::RelativeDataDir {
            path: "data".into(),
        }),
        Box::new(HostError::BadName {
            name: "../x".into(),
        }),
        Box::new(HostError::Outside {
            path: "/etc".into(),
        }),
        Box::new(HostError::Files {
            path: "/data/workers".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(HostError::Prepare {
            why: "bad permissions".into(),
        }),
        Box::new(HostError::Spawn {
            program: "ctxloom-next".into(),
            ext_err_txt: "no such file".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
