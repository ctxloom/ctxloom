use std::fmt;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};

use crate::ids::Process;

/// An agent could not be ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CannotEnd {
    pub pid: u32,
    pub ext_err_txt: String,
}

impl Diagnostic for CannotEnd {
    fn code(&self) -> &str {
        coded_diagnostic::code!("cannot-end")
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("pid", Arg::Uint(u64::from(self.pid))),
            ("ext_err_txt", self.ext_err_txt.as_str().into()),
        ]
    }
}
impl fmt::Display for CannotEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for CannotEnd {}

/// Done by the host: end a leftover agent with everything it started. Only if the number **and** the start time still say the same process.
pub trait Ending: Send + Sync {
    fn end(&self, left: &Process, grace: Duration) -> Result<(), CannotEnd>;
}
