//! The endpoint file: where hooks and the human's diagnostics find the
//! station. Loopback only (D-tls-scope): a record naming any other host is no
//! record, so a file written by hand or by a bug never sends a client off the
//! machine.

/// A station's loopback address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointRecord {
    pub host: String,
    pub port: u16,
}

/// The hosts a record may name.
const LOOPBACK: [&str; 2] = ["127.0.0.1", "::1"];

impl EndpointRecord {
    /// The IPv4 loopback at `port`.
    pub fn loopback(port: u16) -> EndpointRecord {
        EndpointRecord {
            host: "127.0.0.1".to_string(),
            port,
        }
    }

    /// The record as the file holds it: `host:port`, one line (`[::1]:port` for IPv6).
    pub fn to_text(&self) -> String {
        match self.host.contains(':') {
            true => format!("[{}]:{}\n", self.host, self.port),
            false => format!("{}:{}\n", self.host, self.port),
        }
    }

    /// The record `text` holds, none for anything but a loopback address and a port.
    pub fn parse(text: &str) -> Option<EndpointRecord> {
        let (host, port) = text.trim().rsplit_once(':')?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port: u16 = port.parse().ok()?;
        (LOOPBACK.contains(&host) && port != 0).then(|| EndpointRecord {
            host: host.to_string(),
            port,
        })
    }
}

/// Where the record is published: the root's is a file under the site's home
/// (`<site home>/station/endpoint`, mode 0600), a test's a cell.
pub trait EndpointFile {
    fn publish(&mut self, record: &EndpointRecord) -> Result<(), String>;
    /// Take the record away: nothing is left naming a station that is gone.
    fn retract(&mut self);
}

#[cfg(test)]
#[path = "endpoint.test.rs"]
mod tests;
