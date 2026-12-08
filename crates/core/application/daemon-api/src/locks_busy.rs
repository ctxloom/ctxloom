//! The marker of a status read that did not wait. `GetDaemon`, and the
//! warnings every answer carries, are answered from what the loop's locks
//! give at once ([`crate::Hosting::glance`]); a lock the loop (or a fold)
//! holds is not waited for, so a stuck holder can never stall the status that
//! would tell of it. What could not be read is left out of the answer and
//! named here, so a busy answer is never taken for an empty one. A lock found
//! busy answer after answer is itself the sign of a wedge.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_proto::v1;

/// These locks were held when the daemon was asked: what they guard (what it
/// hosts, where a projection is behind, its endpoint and phase) is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocksBusy {
    /// The locks, by name, as `a, b`.
    pub locks: String,
}

impl LocksBusy {
    /// The notice `Daemon.warnings` carries: its code, its args and its
    /// en-US text.
    pub fn notice(&self) -> v1::Notice {
        v1::Notice {
            code: self.code().to_string(),
            args: run_control::client::flat_args(self),
            text: self.to_string(),
        }
    }
}

impl fmt::Display for LocksBusy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for LocksBusy {}

impl Diagnostic for LocksBusy {
    fn code(&self) -> &str {
        code!("locks-busy")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("locks", self.locks.as_str().into())]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(LocksBusy {
        locks: "board".to_string(),
    })]
}

#[cfg(test)]
#[path = "locks_busy.test.rs"]
mod tests;
