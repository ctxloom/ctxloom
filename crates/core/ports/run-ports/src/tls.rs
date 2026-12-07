//! What a client is told of a listener's certificate, and the names a
//! container listener's certificate is asked for (owner rulings 2026-11-09,
//! items 35-37). The certificate itself, and the identity that holds its
//! key, are `local-record`'s ([`PublicCert`]) and `local-tls` mints them: the
//! user daemon's own is minted there at each start. [`CertNames::for_plan`]
//! and the environment form of the certificate ([`cert_to_env_value`],
//! [`cert_from_environment`]) are KEPT for M10b's container arrival (OD-13).
//!
//! TLS authenticates the SERVER to the child; the per-run bearer authenticates
//! the child. The certificate is self-signed and the child's SOLE trust root.
//! It is PUBLIC (its DER travels in an environment variable as one line of
//! base64); the private key stays in the process that serves the listener.

use std::collections::BTreeSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::bind::BindPlan;

/// Every address a child may dial for one run: the ips and the dns names the
/// certificate must cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertNames {
    ips: Vec<IpAddr>,
    dns: Vec<String>,
}

impl CertNames {
    /// These names, sorted, none twice.
    pub fn new(ips: Vec<IpAddr>, dns: Vec<String>) -> CertNames {
        CertNames {
            ips: ips
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            dns: dns
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }
    }

    /// The loopback addresses, the bind and the told host of `plan`.
    pub fn for_plan(plan: &BindPlan) -> CertNames {
        let mut ips = BTreeSet::from([
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            plan.bind_addr,
        ]);
        let mut dns = BTreeSet::new();
        match plan.told_host.parse::<IpAddr>() {
            Ok(told) => ips.insert(told),
            Err(_) => dns.insert(plan.told_host.clone()),
        };
        CertNames {
            ips: ips.into_iter().collect(),
            dns: dns.into_iter().collect(),
        }
    }

    /// The IP addresses, sorted, none twice.
    pub fn ips(&self) -> Vec<IpAddr> {
        self.ips.clone()
    }

    /// The dns names, sorted, none twice.
    pub fn dns(&self) -> Vec<String> {
        self.dns.clone()
    }
}

/// The listener's certificate as a child holds it: DER, public.
pub use local_record::PublicCert;

/// `cert` as the one line of base64 an environment variable holds.
pub fn cert_to_env_value(cert: &PublicCert) -> String {
    cert.to_base64()
}

/// The certificate an environment variable's text holds, or why it holds none.
pub fn cert_from_env_value(text: &str) -> Result<PublicCert, CertError> {
    PublicCert::from_base64(text).map_err(|_| CertError::Malformed {
        length: text.len() as u64,
    })
}

/// The certificate the environment's variable holds: missing when unset or
/// empty.
pub fn cert_from_environment(value: Option<&str>) -> Result<PublicCert, CertError> {
    match value {
        None | Some("") => Err(CertError::Missing),
        Some(text) => cert_from_env_value(text),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CertError {
    /// There is none.
    Missing,
    /// It is not base64 of a DER certificate. The text is not echoed.
    Malformed { length: u64 },
}

impl fmt::Display for CertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for CertError {
    fn code(&self) -> &str {
        match self {
            CertError::Missing => code!("cert-missing"),
            CertError::Malformed { .. } => code!("cert-malformed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CertError::Missing => Vec::new(),
            CertError::Malformed { length } => vec![("length", (*length).into())],
        }
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(CertError::Missing),
        Box::new(CertError::Malformed { length: 3 }),
    ]
}

#[cfg(test)]
#[path = "tls.test.rs"]
mod tests;
