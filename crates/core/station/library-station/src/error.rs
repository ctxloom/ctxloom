//! Why a write pipeline step did not complete. The station's own vocabulary:
//! it carries no API type, so a station hosted in a runner or the site
//! station speaks it as the daemon does. Each variant mirrors what the
//! daemon's API says of the same failure one-to-one, which the daemon maps
//! thinly (`daemon-api`).

use std::fmt;

use angzarr_embedded::Rejected;
use coded_diagnostic::{code, Arg, Diagnostic};
use library_tree::LibraryTreeRejection;
use sessions::IdInvalid;

/// A pipeline step that did not complete.
#[derive(Debug)]
pub enum StationError {
    /// Something broke (the store, the kernel, a missing port): an internal
    /// failure.
    Failed { detail: String },
    /// A port failed in a diagnostic of its own: its code and its flattened
    /// args, which are said in that diagnostic's words.
    Diagnosed {
        code: String,
        args: Vec<(String, String)>,
    },
    /// The library domain refused the write.
    Refused(LibraryTreeRejection),
    /// The kernel rejected a command, with the domain's own refusal.
    Rejected(Box<Rejected>),
    /// A request id that is no UUID.
    RequestIdInvalid(IdInvalid),
}

impl StationError {
    /// A failure of `cause`, said in its Debug words.
    pub fn failed(cause: impl fmt::Debug) -> StationError {
        StationError::Failed {
            detail: format!("{cause:?}"),
        }
    }
}

impl StationError {
    /// A failure said in `cause`'s own code and args: each arg in order, an
    /// integer as its digits, a wrapped cause as its code under the arg's
    /// name and each of its own args under `<name>.<arg>` (the wire's
    /// flattening).
    pub fn diagnosed(cause: &dyn Diagnostic) -> StationError {
        let mut args = Vec::new();
        flatten(cause, "", &mut args);
        StationError::Diagnosed {
            code: cause.code().to_string(),
            args,
        }
    }
}

fn flatten(d: &dyn Diagnostic, prefix: &str, flat: &mut Vec<(String, String)>) {
    for (name, arg) in d.args() {
        let name = format!("{prefix}{name}");
        let value = match arg {
            Arg::Int(n) => n.to_string(),
            Arg::Uint(n) => n.to_string(),
            Arg::Str(text) => text,
            Arg::Nested(cause) => {
                flat.push((name.clone(), cause.code().to_string()));
                flatten(cause.as_ref(), &format!("{name}."), flat);
                continue;
            }
        };
        flat.push((name, value));
    }
}

/// The name of the refusal a kernel rejection carries: its type's last
/// segment (`PathPending`), which holds no brace for a message to trip on.
fn refusal_name(type_url: &str) -> String {
    type_url
        .rsplit(['.', '/'])
        .next()
        .unwrap_or_default()
        .to_string()
}

impl fmt::Display for StationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StationError {
    fn code(&self) -> &str {
        match self {
            StationError::Failed { .. } => code!("failed"),
            StationError::Diagnosed { code, .. } => code,
            StationError::Refused(_) => code!("refused"),
            StationError::Rejected(_) => code!("rejected"),
            StationError::RequestIdInvalid(_) => code!("request-id-invalid"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StationError::Failed { detail } => vec![("detail", detail.as_str().into())],
            StationError::Diagnosed { args, .. } => args
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str().into()))
                .collect(),
            StationError::Refused(rejection) => vec![("why", rejection.to_string().into())],
            StationError::Rejected(rejected) => vec![(
                "why",
                refusal_name(&rejected.refusal_object().type_url).into(),
            )],
            StationError::RequestIdInvalid(invalid) => vec![("id", invalid.id.as_str().into())],
        }
    }
}

/// One value of every variant that has a message of this crate's (a
/// `Diagnosed` one speaks its inner diagnostic's words).
#[cfg(any(test, feature = "test-support"))]
pub fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(StationError::Failed {
            detail: "the store refused".to_string(),
        }),
        Box::new(StationError::Refused(LibraryTreeRejection::PlanStale {
            path: "config.yaml".to_string(),
            expected: "a".to_string(),
            found: "b".to_string(),
        })),
        Box::new(StationError::RequestIdInvalid(IdInvalid {
            id: "nope".to_string(),
        })),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
