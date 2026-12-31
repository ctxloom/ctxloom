//! One question to a model: what ctxloom asks for itself (a title), and no more than that. A call has no tools, no servers, no
//! prompts and no conversation; it is text in and one answer out.

use std::fmt;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};

/// Why a question came to no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelFailure {
    /// The provider's usage limit is reached; `lifts_at` is when it lifts, if the provider said, as the time since the Unix epoch.
    UsageLimit { lifts_at: Option<Duration> },
    /// The program has no login (no credential was handed on by name).
    NoLogin,
    /// The program could not be run, took too long, or answered nothing; `why` holds no secret.
    Failed { why: String },
}

impl Diagnostic for ModelFailure {
    fn code(&self) -> &str {
        match self {
            ModelFailure::UsageLimit { .. } => run_ports_code!("model-usage-limit"),
            ModelFailure::NoLogin => run_ports_code!("model-no-login"),
            ModelFailure::Failed { .. } => run_ports_code!("model-failed"),
        }
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ModelFailure::UsageLimit { .. } | ModelFailure::NoLogin => Vec::new(),
            ModelFailure::Failed { why } => vec![("why", why.as_str().into())],
        }
    }
}

impl fmt::Display for ModelFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ModelFailure {}

/// Asks a model one question. Blocking: the caller puts it on a thread of its own. A start of the program is its end too: nothing
/// stays running after the answer, and nothing is kept on disk.
pub trait Model: Send + Sync {
    /// `model` as the program names it; `request` is the text, never an argument of a command line.
    fn ask(&self, model: &str, request: &str) -> Result<String, ModelFailure>;
}
