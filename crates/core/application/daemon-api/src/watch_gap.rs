//! A `WatchLibrary` whose cursor the checkout log has outrun: changes after
//! it were dropped from the ring, so what is left would pass for everything.
//! The watch is answered `daemon-api-library-watch-gap` and ends; the client
//! reads the trees afresh (each change carries its tree's sequence) and
//! watches again.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A watch fell further behind than the log keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryWatchGap {
    /// The place of the last change the watch was told.
    pub cursor: u64,
}

impl fmt::Display for LibraryWatchGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for LibraryWatchGap {}

impl Diagnostic for LibraryWatchGap {
    fn code(&self) -> &str {
        code!("library-watch-gap")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("cursor", Arg::Uint(self.cursor))]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(LibraryWatchGap { cursor: 17 })]
}

#[cfg(test)]
#[path = "watch_gap.test.rs"]
mod tests;
