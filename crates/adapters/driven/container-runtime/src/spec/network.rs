//! The network of a container: stated in the spec, never inherited.
//!
//! A rootless podman container's network is whatever the user's
//! `containers.conf` (`default_rootless_network_cmd`) says: pasta by podman 5's
//! own default, slirp4netns where the user set it. The two differ in what
//! they reach, so the spec names its mode: `--network pasta`, and for each
//! listed host port a pasta `-T` (container-namespace to host-loopback
//! forward). Nothing else is forwarded and host networking is never produced.
//! docker and rootful podman have no pasta; their spec states no network.

use super::{Cli, Ownership, Violation, Why};

/// The host loopback ports a container may reach; empty, none (the default).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    host_ports: Vec<u16>,
}

impl Network {
    /// A network that forwards exactly `ports` of the host's loopback.
    pub fn host_ports(ports: Vec<u16>) -> Network {
        Network { host_ports: ports }
    }

    pub(super) fn forwards(&self) -> bool {
        !self.host_ports.is_empty()
    }

    /// The value of `--network` for an engine, or none where the engine has
    /// no pasta to state.
    pub(super) fn argument(&self, cli: Cli, ownership: Ownership) -> Option<String> {
        if cli != Cli::Podman || ownership != Ownership::Rootless {
            return None;
        }
        let forwards: Vec<String> = self
            .host_ports
            .iter()
            .map(|port| format!("-T,{port}"))
            .collect();
        Some(match forwards.is_empty() {
            true => "pasta".to_string(),
            false => format!("pasta:{}", forwards.join(",")),
        })
    }

    /// No port is 0, none is listed twice, none is a port of the daemon.
    pub(super) fn check(&self, daemon_ports: &[u16]) -> Result<(), Violation> {
        for (at, port) in self.host_ports.iter().enumerate() {
            if *port == 0 || self.host_ports[..at].contains(port) {
                return Err(Violation::new(port.to_string(), Why::HostPortInvalid));
            }
            if daemon_ports.contains(port) {
                return Err(Violation::new(port.to_string(), Why::HostPortIsTheDaemons));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "network.test.rs"]
mod tests;
