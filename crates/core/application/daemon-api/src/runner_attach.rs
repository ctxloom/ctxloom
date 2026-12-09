//! What the daemon says when a runner's control stream or the daemon's own
//! send to one goes wrong (design 3.2). Each is a refusal of the stream, not
//! a record: nothing here is a fact.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

macro_rules! runner_error {
    ($(#[$doc:meta])* $name:ident, $code:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            /// The run (UUID text) the runner holds.
            pub run: String,
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                coded_diagnostic::display(self, f)
            }
        }

        impl std::error::Error for $name {}

        impl Diagnostic for $name {
            fn code(&self) -> &str {
                code!($code)
            }

            fn args(&self) -> Vec<(&str, Arg)> {
                vec![("run", self.run.as_str().into())]
            }
        }
    };
}

runner_error!(
    /// A runner's control stream opened without a `Hello` as its first
    /// message.
    HelloMissing,
    "runner-hello-missing"
);
runner_error!(
    /// A message was sent to a runner that is not attached to this daemon.
    NotAttached,
    "runner-not-attached"
);
runner_error!(
    /// A runner's control stream holds more unread messages than it may: the
    /// daemon does not wait for it.
    Backlogged,
    "runner-backlogged"
);

/// The runner's Turn stream was dialled at a daemon that does not serve it
/// yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnNotServed;

impl fmt::Display for TurnNotServed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for TurnNotServed {}

impl Diagnostic for TurnNotServed {
    fn code(&self) -> &str {
        code!("runner-turn-not-served")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        Vec::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    let run = "5f0c7a52-1111-5111-8111-000000000001".to_string();
    vec![
        Box::new(HelloMissing { run: run.clone() }),
        Box::new(NotAttached { run: run.clone() }),
        Box::new(Backlogged { run }),
        Box::new(TurnNotServed),
    ]
}
