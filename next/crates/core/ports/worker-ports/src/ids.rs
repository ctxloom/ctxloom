use std::fmt;

use coded_diagnostic::Arg;

macro_rules! name {
    ($(#[$doc:meta])* $type:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $type(String);

        impl $type {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl From<&str> for $type {
            fn from(s: &str) -> Self {
                Self(s.to_owned())
            }
        }
        impl From<String> for $type {
            fn from(s: String) -> Self {
                Self(s)
            }
        }
        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl From<&$type> for Arg {
            fn from(v: &$type) -> Arg {
                Arg::Str(v.0.clone())
            }
        }
    };
}

name!(
    /// One run of a worker's agent: a worker has one run at a time, and a new run for each start and each resume.
    RunId
);
name!(
    /// A worker's harp name (adjective-noun).
    WorkerName
);
name!(
    /// The program's own id of its conversation, as the adapter reads it from the program.
    ConversationId
);
name!(
    /// Made by the client of the door once, and kept while it repeats a call.
    CallId
);

/// An agent process, told by number **and** start time: a number alone may be another process by now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    /// The start time as the platform spells it; only compared for equality.
    pub started: String,
    /// Where the program runs, as the adapter names it (a scope, a group); empty when nowhere in particular. In a container: the
    /// word `container:` and the container's name, by which the agent is known there (see [`Process::container`]).
    pub place: String,
}

/// What [`Process::place`] starts with for an agent in a container.
pub const IN_CONTAINER: &str = "container:";

impl Process {
    /// The container that the agent runs in, by its name, if it runs in one: the process that is told is then the runtime's own, and
    /// the container is what ends the agent and is cleared away after a crash.
    pub fn container(&self) -> Option<&str> {
        self.place
            .strip_prefix(IN_CONTAINER)
            .filter(|name| !name.is_empty())
    }
}

/// Where the agent dials, and the key it shows. The key is a secret: it is in no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct DoorAddress {
    pub endpoint: String,
    key: String,
}

impl DoorAddress {
    pub fn new(endpoint: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            key: key.into(),
        }
    }

    /// The key itself, for the one environment variable or header it is given to.
    pub fn expose_key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for DoorAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DoorAddress")
            .field("endpoint", &self.endpoint)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// What went wrong in one port call, in the words of the part that failed.
macro_rules! failure {
    ($(#[$doc:meta])* $type:ident, $code:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $type {
            pub why: String,
        }

        impl $type {
            pub fn new(why: impl Into<String>) -> Self {
                Self { why: why.into() }
            }
        }
        impl Diagnostic for $type {
            fn code(&self) -> &str {
                coded_diagnostic::code!($code)
            }
            fn args(&self) -> Vec<(&str, Arg)> {
                vec![("why", self.why.as_str().into())]
            }
        }
        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                coded_diagnostic::display(self, f)
            }
        }
        impl std::error::Error for $type {}
    };
}
pub(crate) use failure;
