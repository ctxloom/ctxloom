//! Finding an agent that a dead runner left behind: what the program's own files, in a worker's home, say about the
//! processes it runs.
//!
//! A runner that is killed leaves its agent running. The next runner has to end that agent before it starts another
//! (a worker never has two), and the only thing that names it is what the program wrote itself: a file for each process, in
//! the folder it keeps as its configuration. The adapter of the program knows which file, which words in it, and what
//! the program calls the start of its process; this crate only gives the shape.
//!
//! What it answers is a CLAIM: a file stays when its program is killed, so a number in it may be another process's by
//! now. The claim names the number **and** the start of the process, so that whoever ends it can check both and leave
//! a process alone that merely has the same number.

use std::fmt;
use std::path::Path;

use coded_diagnostic::{Arg, Diagnostic};

/// One process that the program's files say it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leftover {
    pub pid: u32,
    /// The start of the process as the program wrote it. Only compared for equality, with what the platform says of the
    /// process that has the number now.
    pub started: String,
    /// Where it was run, as the adapter names it (a scope, a group); empty when nowhere in particular.
    pub place: String,
}

/// What the program's files say could not be read: damaged, or not of a shape the adapter knows. It is "I cannot tell",
/// and never "there is none": an agent might still be running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CannotTell {
    /// The file (or folder) at fault.
    pub path: String,
    pub ext_err_txt: String,
}

impl fmt::Display for CannotTell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for CannotTell {}

impl Diagnostic for CannotTell {
    fn code(&self) -> &str {
        run_ports_code!("cannot-tell-running")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("path", self.path.as_str().into()),
            ("ext_err_txt", self.ext_err_txt.as_str().into()),
        ]
    }
}

/// The processes the program's own files in a worker's home claim to run.
pub trait RunningAgents: Send + Sync {
    /// The claims of the files in `home`, one for each file; empty when the program has left none. A claim may be
    /// stale: its process may be gone, or its number taken by another process, which is for the caller to check by the
    /// number and the start together. A file that is damaged or unknown is an error ([`CannotTell`]), never skipped.
    fn running(&self, home: &Path) -> Result<Vec<Leftover>, CannotTell>;
}

/// One value of every error of this module, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(CannotTell {
        path: "/home/worker/sessions/4242.json".to_string(),
        ext_err_txt: "expected value at line 1".to_string(),
    })]
}

#[cfg(test)]
#[path = "running.test.rs"]
mod tests;
