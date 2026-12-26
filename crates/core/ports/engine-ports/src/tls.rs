//! What a client is told of a listener's certificate (owner rulings
//! 2026-11-09, items 35-37). The certificate itself, and the identity that
//! holds its key, are `local-record`'s ([`PublicCert`]) and `local-tls` mints
//! them: the user daemon's own is minted there at each start. The environment
//! form of the certificate ([`cert_to_env_value`], [`cert_from_environment`])
//! is KEPT for M10b's container arrival (OD-13).
//!
//! TLS authenticates the SERVER to the child; the per-run bearer authenticates
//! the child. The certificate is self-signed and the child's SOLE trust root.
//! It is PUBLIC (its DER travels in an environment variable as one line of
//! base64); the private key stays in the process that serves the listener.

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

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
            CertError::Missing => run_ports_code!("cert-missing"),
            CertError::Malformed { .. } => run_ports_code!("cert-malformed"),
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
