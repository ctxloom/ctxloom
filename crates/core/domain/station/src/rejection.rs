//! Why a command to a station was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum StationRejection {
    /// Another station holds the site's attachment at `epoch`.
    StationHeld { epoch: u32 },
    /// The attach was decided on epoch `seen`, and the site is at `current`.
    StaleEpoch { seen: u32, current: u32 },
    /// The proof is not the digest of an unspent bootstrap.
    BootstrapInvalid,
    /// An attachment with no time to live would lapse as it is made.
    TtlInvalid,
    /// The site is retired: nothing attaches to it again.
    SiteRetired { site: String },
    /// An attach over a silent holder carries no start of the daemon that found it silent.
    DaemonStartMissing,
}

impl fmt::Display for StationRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StationRejection {
    fn code(&self) -> &str {
        match self {
            StationRejection::StationHeld { .. } => code!("held"),
            StationRejection::StaleEpoch { .. } => code!("stale-epoch"),
            StationRejection::BootstrapInvalid => code!("bootstrap-invalid"),
            StationRejection::TtlInvalid => code!("ttl-invalid"),
            StationRejection::SiteRetired { .. } => code!("site-retired"),
            StationRejection::DaemonStartMissing => code!("daemon-start-missing"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StationRejection::StationHeld { epoch } => {
                vec![("epoch", Arg::Uint(u64::from(*epoch)))]
            }
            StationRejection::StaleEpoch { seen, current } => vec![
                ("seen", Arg::Uint(u64::from(*seen))),
                ("current", Arg::Uint(u64::from(*current))),
            ],
            StationRejection::SiteRetired { site } => vec![("site", site.as_str().into())],
            StationRejection::BootstrapInvalid
            | StationRejection::TtlInvalid
            | StationRejection::DaemonStartMissing => Vec::new(),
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
        Box::new(StationRejection::StationHeld { epoch: 3 }),
        Box::new(StationRejection::StaleEpoch {
            seen: 2,
            current: 3,
        }),
        Box::new(StationRejection::BootstrapInvalid),
        Box::new(StationRejection::TtlInvalid),
        Box::new(StationRejection::DaemonStartMissing),
        Box::new(StationRejection::SiteRetired {
            site: "container-7".to_string(),
        }),
    ]
}
