//! The `ContainerRuntimes` port over the docker and podman command lines
//! (S11). Go: `shared/containerprobe` and `isolation/runtime*.go`
//! (release/0.7).
//!
//! A runtime is installed when its binary is an executable file on the
//! searched `PATH`, and reachable when `<bin> info` answers within a bound.
//! The search directories are the caller's, so a test (or a hermetic lane)
//! can hide the machine's runtimes by giving none.

mod bind;
mod exec;
mod images;
mod markers;
mod probe;
mod releases;
mod runtimes;
mod spec;

pub use bind::{
    bind_for, check_plan, BindRefusal, ContainerRuntime, PlatformFacts, Probe, Runtime,
};
pub use images::{HostImages, ImageFailure, ImageLayers};
pub use markers::{markers_from, Machine, Real};
pub use probe::ProbeSite;
pub use releases::HostContainerReleases;
pub use runtimes::{Engine, HostRuntimes, Unavailable, ENGINE_ENV};
pub use spec::{
    AgentSpec, CheckProbe, Cli, ContainerSpec, Flavour, Ids, Mount, MountKind, Ownership, ProbeDir,
    RenderedArgv, SpecKind, SpecRefusal, Violation, Why, LITERAL_ENV, PROBE_DST, PROBE_MARKER,
};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples = bind::diagnostic_samples();
    samples.extend(spec::diagnostic_samples());
    samples.extend(spec::agent_diagnostic_samples());
    samples.extend(images::diagnostic_samples());
    samples
}

#[cfg(test)]
#[path = "markers.test.rs"]
mod markers_tests;

#[cfg(test)]
#[path = "runtimes.test.rs"]
mod runtimes_tests;
