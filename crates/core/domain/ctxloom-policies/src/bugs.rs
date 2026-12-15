//! The bugs a policy answers with: a defect of the wiring, never a business answer,
//! dead-lettered by the runtime. Each has a stable code beginning with the crate's name, its
//! args, and an en-US message in the crate's catalog (`locales/en-US/messages.ftl`).

use coded_diagnostic::code;

#[cfg(any(test, feature = "test-support"))]
use crate::domain::Bug;

/// A refusal the policy has no answer for: its command and the refusal's type name the
/// refused input. A refusal of a command a policy sent that the domain cannot raise, or that
/// means a bug upstream (an owner that holds a child that does not exist).
pub(crate) const REFUSAL_UNANSWERED: &str = code!("refusal-unanswered");

/// A child an owner held that names no session stream: a bug upstream.
pub(crate) const CHILD_NOT_A_SESSION: &str = code!("child-not-a-session");

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every bug, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Bug> {
    vec![
        Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "CloseSession")
            .arg("refusal", "NoSession"),
        Bug::new(CHILD_NOT_A_SESSION).arg("session", "not-a-uuid"),
    ]
}

#[cfg(test)]
#[path = "bugs.test.rs"]
mod tests;
