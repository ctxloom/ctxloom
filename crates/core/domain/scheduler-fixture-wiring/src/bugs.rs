//! The keys of the bugs the dummy's policies answer with: a defect of the wiring, never a
//! business answer, dead-lettered by the runtime. Each has its message in the crate's catalog
//! (`locales/en-US/messages.ftl`).

use coded_diagnostic::code;

/// A refusal the policy has no answer for: its command and the refusal's type name the
/// refused input. An arming is refused only for an empty alarm id or another stream's target,
/// neither of which a dummy's deadline can be.
pub(crate) const REFUSAL_UNANSWERED: &str = code!("refusal-unanswered");

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[cfg(test)]
#[path = "bugs.test.rs"]
mod tests;
