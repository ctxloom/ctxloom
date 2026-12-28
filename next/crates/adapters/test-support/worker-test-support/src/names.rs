//! The names a scenario says the program is to give the workers it makes, in the order of the scenario: one to a line in `names` of
//! the test home. A name that the program has already used is passed over.

use std::path::{Path, PathBuf};

/// The names of a test home.
#[derive(Clone, Debug)]
pub struct TestNames {
    file: PathBuf,
}

impl TestNames {
    /// The names of the test home at `home`.
    pub fn open(home: &Path) -> TestNames {
        TestNames {
            file: home.join("names"),
        }
    }

    /// The first name of the file that `taken` does not say is in use; `None` when the file has none left, or is not there.
    pub fn next(&self, taken: &dyn Fn(&str) -> bool) -> Option<String> {
        let text = std::fs::read_to_string(&self.file).ok()?;
        text.lines()
            .map(str::trim)
            .find(|name| !name.is_empty() && !taken(name))
            .map(str::to_owned)
    }
}

#[cfg(test)]
#[path = "names.test.rs"]
mod tests;
