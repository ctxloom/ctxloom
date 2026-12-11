//! What the daemon says when a runner's control or Turn stream, or the
//! daemon's own send to one, goes wrong (design 3.2, 3.3). Each is a refusal
//! of the stream, not a record: nothing here is a fact.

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

runner_error!(
    /// A runner's Turn stream opened without an `Open` as its first message.
    OpenMissing,
    "runner-open-missing"
);

runner_error!(
    /// A runner's `Record` named none of its own streams to record on.
    StreamMissing,
    "runner-stream-missing"
);

runner_error!(
    /// A runner's `Record` carried no fact, or its `Send` no command.
    WriteEmpty,
    "runner-write-empty"
);

/// A runner's `Send` named a session or a command id that is not UUID text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdMalformed {
    /// The run (UUID text) the runner holds.
    pub run: String,
    /// The request's field: `session` or `command_id`.
    pub field: String,
    pub value: String,
}

impl fmt::Display for IdMalformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for IdMalformed {}

impl Diagnostic for IdMalformed {
    fn code(&self) -> &str {
        code!("runner-id-malformed")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("run", self.run.as_str().into()),
            ("field", self.field.as_str().into()),
            ("value", self.value.as_str().into()),
        ]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    let run = "5f0c7a52-1111-5111-8111-000000000001".to_string();
    vec![
        Box::new(HelloMissing { run: run.clone() }),
        Box::new(NotAttached { run: run.clone() }),
        Box::new(Backlogged { run: run.clone() }),
        Box::new(OpenMissing { run: run.clone() }),
        Box::new(StreamMissing { run: run.clone() }),
        Box::new(WriteEmpty { run: run.clone() }),
        Box::new(IdMalformed {
            run,
            field: "session".to_string(),
            value: "not-a-uuid".to_string(),
        }),
    ]
}
