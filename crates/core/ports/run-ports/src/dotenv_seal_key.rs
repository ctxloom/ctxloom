//! The notice that a project's `.env` names a seal key: the file is not a key
//! source, so the line has no effect, and the launch says so once per name.
//! The detector reads the file's text for NAMES alone; no value is kept.

use coded_diagnostic::{code, Arg, Diagnostic};

/// The names the `.env` once gave keys by, ignored now.
pub const SEAL_KEY_NAMES: [&str; 2] = ["CTXLOOM_SEAL_KEY", "CTXLOOM_SEAL_KEY_PREVIOUS"];

/// Which of [`SEAL_KEY_NAMES`] a line of `text` names (`NAME=...`, with an
/// optional `export `; a `#` comment names nothing), each once, in the order
/// of [`SEAL_KEY_NAMES`].
pub fn seal_key_names_in(text: &str) -> Vec<&'static str> {
    let named = |wanted: &str| {
        text.lines().any(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").map_or(line, str::trim_start);
            line.split_once('=')
                .is_some_and(|(name, _)| !line.starts_with('#') && name.trim() == wanted)
        })
    };
    SEAL_KEY_NAMES
        .into_iter()
        .filter(|name| named(name))
        .collect()
}

/// A project's `.env` names `variable` as a seal key: ignored. The name,
/// never the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotenvSealKeyIgnored {
    pub variable: String,
}

impl std::fmt::Display for DotenvSealKeyIgnored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for DotenvSealKeyIgnored {}

impl Diagnostic for DotenvSealKeyIgnored {
    fn code(&self) -> &str {
        code!("dotenv-seal-key-ignored")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("variable", self.variable.as_str().into())]
    }
}

/// One value of every diagnostic, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(DotenvSealKeyIgnored {
        variable: SEAL_KEY_NAMES[0].to_string(),
    })]
}

#[cfg(test)]
#[path = "dotenv_seal_key.test.rs"]
mod tests;
