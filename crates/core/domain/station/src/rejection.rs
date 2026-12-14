//! Why a command to a station was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum StationRejection {
    /// The proof is not the digest of an unspent bootstrap.
    BootstrapInvalid,
    /// The site is retired: nothing attaches to it again.
    SiteRetired { site: String },
}

impl fmt::Display for StationRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StationRejection {
    fn code(&self) -> &str {
        match self {
            StationRejection::BootstrapInvalid => code!("bootstrap-invalid"),
            StationRejection::SiteRetired { .. } => code!("site-retired"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StationRejection::SiteRetired { site } => vec![("site", site.as_str().into())],
            StationRejection::BootstrapInvalid => Vec::new(),
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(StationRejection::BootstrapInvalid),
        Box::new(StationRejection::SiteRetired {
            site: "container-7".to_string(),
        }),
    ]
}
