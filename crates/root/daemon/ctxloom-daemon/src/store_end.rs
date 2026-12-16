//! A store lost for good, or its writer wedged: the conditions angzarr names
//! `STORE_LOST` and `WRITER_WEDGED` (decision 14.164, `health.md` section 3), the two
//! a restart mends and nothing in process does. At 9d6f34c an application whose
//! store is lost ends its bus serve for good and never rejoins it, and a wedged
//! writer is not cleared by waiting: restarting is the host's (owner ruling
//! 2026-12-16). The daemon ends non-zero with the coded cause, which its
//! supervisor reads as a crash and restarts under a backoff; no retry and no
//! rebuild of the application in process.
//!
//! The conditions that only drain (`STORE_LOCKED`, `UNWRITABLE`, ...) are not here: they
//! clear on their own, and the daemon does not exit for them.
//!
//! The watch awaits angzarr's own change notification
//! ([`RuntimeConditions::changed`]); nothing polls it.

use std::fmt;

use angzarr_embedded::angzarr_ports::runtime_readiness::{NextChange, RuntimeConditions};
use angzarr_embedded::v1::RuntimeCondition;
use coded_diagnostic::{code, Arg, Diagnostic};

/// What ended the daemon's store for good, with the code of the failure angzarr
/// last saw set the condition (`none` when it kept none).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum StoreEnd {
    /// `STORE_LOST`: the store's file is gone or damaged beyond use.
    Lost { cause: String },
    /// `WRITER_WEDGED`: a write has held the store's lock past its bound.
    Wedged { cause: String },
}

impl fmt::Display for StoreEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StoreEnd {
    fn code(&self) -> &str {
        match self {
            StoreEnd::Lost { .. } => code!("store-lost"),
            StoreEnd::Wedged { .. } => code!("store-wedged"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        let (StoreEnd::Lost { cause } | StoreEnd::Wedged { cause }) = self;
        vec![("cause", cause.as_str().into())]
    }
}

/// The daemon's watch of its core's runtime conditions.
pub(crate) struct StoreWatch {
    conditions: RuntimeConditions,
}

impl StoreWatch {
    /// A watch of `conditions`.
    pub(crate) fn of(conditions: RuntimeConditions) -> StoreWatch {
        StoreWatch { conditions }
    }

    /// The end the conditions hold now, if they hold one: lost before wedged.
    pub(crate) fn ended(&self) -> Option<StoreEnd> {
        let readiness = self.conditions.readiness();
        let cause_of = |condition: RuntimeCondition| {
            readiness
                .failures
                .iter()
                .find(|failure| failure.condition == condition as i32)
                .and_then(|failure| failure.cause.as_ref())
                .map_or_else(|| "none".to_string(), |cause| cause.code.clone())
        };
        if self.conditions.holds(RuntimeCondition::StoreLost) {
            return Some(StoreEnd::Lost {
                cause: cause_of(RuntimeCondition::StoreLost),
            });
        }
        if self.conditions.holds(RuntimeCondition::WriterWedged) {
            return Some(StoreEnd::Wedged {
                cause: cause_of(RuntimeCondition::WriterWedged),
            });
        }
        None
    }

    /// A future that resolves at the next change of the conditions after now.
    /// Taken at the top of a round, before `ended` is asked, so a change
    /// between the two is not missed.
    pub(crate) fn next_change(&self) -> NextChange {
        self.conditions.changed(self.conditions.version())
    }
}

/// One value of every end, for the catalog tests.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(StoreEnd::Lost {
            cause: "angzarr-ports-store-lost".to_string(),
        }),
        Box::new(StoreEnd::Wedged {
            cause: "none".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "store_end.test.rs"]
mod tests;
