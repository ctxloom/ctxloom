use std::any::Any;
use std::fmt;
use std::io;

use coded_diagnostic::{Arg, Diagnostic};

use crate::ids::WorkerName;

/// The lock, held: dropping it lets go. The agent does not inherit it, so the lock is free the moment its holder dies, though the agent lives.
pub struct Held {
    _holder: Box<dyn Any + Send + Sync>,
}

impl Held {
    /// The holder is whatever the host keeps the lock in (a file handle).
    pub fn new(holder: impl Any + Send + Sync) -> Held {
        Held {
            _holder: Box::new(holder),
        }
    }
}

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Held")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// Another runner holds it.
    ByAnother { worker: WorkerName },
    /// The lock could not be examined.
    Unreadable {
        worker: WorkerName,
        ext_err_txt: String,
    },
}

impl Diagnostic for Taken {
    fn code(&self) -> &str {
        match self {
            Taken::ByAnother { .. } => coded_diagnostic::code!("lock-taken"),
            Taken::Unreadable { .. } => coded_diagnostic::code!("lock-unreadable"),
        }
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Taken::ByAnother { worker } => vec![("worker", worker.into())],
            Taken::Unreadable {
                worker,
                ext_err_txt,
            } => {
                vec![
                    ("worker", worker.into()),
                    ("ext_err_txt", ext_err_txt.as_str().into()),
                ]
            }
        }
    }
}

impl fmt::Display for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for Taken {}

/// The lock that says a runner lives.
pub trait RunnerLock: Send + Sync {
    fn take(&self, worker: &WorkerName) -> Result<Held, Taken>;
    fn is_held(&self, worker: &WorkerName) -> io::Result<bool>;
    /// Blocks until nobody holds it: one thread for each worker watched.
    fn wait_until_free(&self, worker: &WorkerName) -> io::Result<()>;
}
