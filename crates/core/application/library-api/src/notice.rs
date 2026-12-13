//! The crate's catalog: its messages and one sample of each diagnostic.

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every diagnostic with a message of this crate's.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    crate::name_refused::samples()
}

#[cfg(test)]
#[path = "notice.test.rs"]
mod tests;
