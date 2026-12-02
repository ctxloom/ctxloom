//! What a hook listener binds and what a child is told: the runtime-free plan
//! (owner ruling 2026-11-09, item 33). The bind address and the address told
//! to the child are kept apart. The rows that decide a plan per container
//! runtime live in the `container-runtime` adapter, the one crate that names
//! the runtimes.

use std::net::IpAddr;

use crate::Arrival;

/// Where to bind and what to tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindPlan {
    /// The address the listener binds (port 0: the system gives one).
    pub bind_addr: IpAddr,
    /// The host the child is told to dial: an IP literal equal to the bind, or
    /// the runtime's alias for the host.
    pub told_host: String,
    /// What the listener declares of its requests.
    pub arrival: Arrival,
    /// The bound port must be forwarded into the child (podman's `pasta -T`).
    pub forward_port: bool,
}
