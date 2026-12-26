//! Why a step failed, said in a word the report counts by. A failure's message begins with its reason in brackets, so the report
//! reads it back from the text a scenario ended with.

use std::fmt;

/// The reasons. Only `Wrong` is a check that found a wrong answer; the others say what is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Why {
    /// Nothing of ctxloom-next runs in the test home: the program, its daemon, runner or supervisor does not exist yet.
    NoDaemon,
    /// A command of the person's came back with nothing: the program has no such command yet.
    NotBuilt,
    /// The step cannot be written without a decision on the program's behaviour.
    Undecided,
    /// The sentence has no step. Never a reason a scenario may end with.
    NoStep,
    /// The sentence is about a part that is out of this slice, and its step is not written.
    OutOfSlice,
    /// A check ran and the answer was wrong.
    Wrong,
}

impl Why {
    pub const ALL: [Why; 6] = [
        Why::NoDaemon,
        Why::NotBuilt,
        Why::Undecided,
        Why::NoStep,
        Why::OutOfSlice,
        Why::Wrong,
    ];

    pub fn tag(self) -> &'static str {
        match self {
            Why::NoDaemon => "no daemon",
            Why::NotBuilt => "not built",
            Why::Undecided => "undecided",
            Why::NoStep => "no step",
            Why::OutOfSlice => "out of slice",
            Why::Wrong => "wrong",
        }
    }

    /// The reason a message begins with.
    pub fn of_message(message: &str) -> Option<Why> {
        let rest = message.trim_start().strip_prefix('[')?;
        let (tag, _) = rest.split_once(']')?;
        Why::ALL.into_iter().find(|w| w.tag() == tag)
    }
}

/// A failed step.
#[derive(Clone, Debug)]
pub struct Failure {
    pub why: Why,
    pub text: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.why.tag(), self.text)
    }
}

impl Failure {
    pub fn new(why: Why, text: impl Into<String>) -> Failure {
        Failure {
            why,
            text: text.into(),
        }
    }
}

pub type Check = Result<(), Failure>;

pub fn wrong(text: impl Into<String>) -> Failure {
    Failure::new(Why::Wrong, text)
}

pub fn no_daemon(text: impl Into<String>) -> Failure {
    Failure::new(Why::NoDaemon, text)
}

pub fn undecided(text: impl Into<String>) -> Failure {
    Failure::new(Why::Undecided, text)
}

pub fn out_of_slice(text: impl Into<String>) -> Failure {
    Failure::new(Why::OutOfSlice, text)
}

/// A check: `Ok` when `holds`, else a wrong answer saying `what`.
pub fn expect(holds: bool, what: impl FnOnce() -> String) -> Check {
    if holds {
        Ok(())
    } else {
        Err(wrong(what()))
    }
}

#[cfg(test)]
#[path = "reasons.test.rs"]
mod tests;
