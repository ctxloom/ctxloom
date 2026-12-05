//! What this crate says beside a credential row: each line is a code and
//! its args, its words in `locales/en-US/messages.ftl`, and rendered where
//! the row is made (with the runs catalog's, which the file-only words come
//! from).

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A line of a credential row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Note {
    /// How the human supplies claude's token: minted with claude's own flow
    /// and kept in their environment or secret manager.
    ClaudeRemedy,
    /// A credential to export: the variables, any one of them.
    Export { variables: String },
    /// A credential nobody needs: the engine runs keyless.
    Keyless { variables: String, engine: String },
    /// What a child needs when the primary signs in without the credential:
    /// the one variable of the source.
    ChildRemedyOne { variable: String, engine: String },
    /// As [`Note::ChildRemedyOne`], for a source of several variables.
    ChildRemedyMany { variables: String, engine: String },
    /// As [`Note::ChildRemedyOne`], where claude's own token flow makes the
    /// variable.
    ChildRemedyOneClaude { variable: String, engine: String },
    /// As [`Note::ChildRemedyMany`], where claude's own token flow makes one
    /// of the variables.
    ChildRemedyManyClaude { variables: String, engine: String },
    /// A child's refusal (already said), and that the primary signs in with
    /// the engine's own login instead.
    PrimarySignsInEngine { refused: String, engine: String },
    /// A child's refusal (already said), and that the primary signs in with
    /// the file the source names instead.
    PrimarySignsInFile { refused: String, engine: String },
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Note {
    fn code(&self) -> &str {
        match self {
            Note::ClaudeRemedy => code!("claude-remedy"),
            Note::Export { .. } => code!("export"),
            Note::Keyless { .. } => code!("keyless"),
            Note::ChildRemedyOne { .. } => code!("child-remedy-one"),
            Note::ChildRemedyMany { .. } => code!("child-remedy-many"),
            Note::ChildRemedyOneClaude { .. } => code!("child-remedy-one-claude"),
            Note::ChildRemedyManyClaude { .. } => code!("child-remedy-many-claude"),
            Note::PrimarySignsInEngine { .. } => code!("primary-signs-in-engine"),
            Note::PrimarySignsInFile { .. } => code!("primary-signs-in-file"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Note::ClaudeRemedy => Vec::new(),
            Note::Export { variables } => vec![("variables", variables.as_str().into())],
            Note::Keyless { variables, engine } => vec![
                ("variables", variables.as_str().into()),
                ("engine", engine.as_str().into()),
            ],
            Note::ChildRemedyOne { variable, engine }
            | Note::ChildRemedyOneClaude { variable, engine } => vec![
                ("variable", variable.as_str().into()),
                ("engine", engine.as_str().into()),
            ],
            Note::ChildRemedyMany { variables, engine }
            | Note::ChildRemedyManyClaude { variables, engine } => vec![
                ("variables", variables.as_str().into()),
                ("engine", engine.as_str().into()),
            ],
            Note::PrimarySignsInEngine { refused, engine }
            | Note::PrimarySignsInFile { refused, engine } => vec![
                ("refused", refused.as_str().into()),
                ("engine", engine.as_str().into()),
            ],
        }
    }
}

/// `note` in this crate's en-US words.
pub(crate) fn said(note: &Note) -> String {
    struct Said<'a>(&'a Note);
    impl fmt::Display for Said<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            coded_diagnostic::catalog::render(EN_US.1, self.0, f)
        }
    }
    Said(note).to_string()
}

/// One value of every note, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    vec![
        Box::new(Note::ClaudeRemedy),
        Box::new(Note::Export {
            variables: s("OPENAI_API_KEY or OPENROUTER_API_KEY"),
        }),
        Box::new(Note::Keyless {
            variables: s("OPENAI_API_KEY, OPENROUTER_API_KEY"),
            engine: s("opencode"),
        }),
        Box::new(Note::ChildRemedyOne {
            variable: s("TEAM_TOKEN"),
            engine: s("mock"),
        }),
        Box::new(Note::ChildRemedyMany {
            variables: s("A, B"),
            engine: s("mock"),
        }),
        Box::new(Note::ChildRemedyOneClaude {
            variable: s("CLAUDE_CODE_OAUTH_TOKEN"),
            engine: s("claude-code"),
        }),
        Box::new(Note::ChildRemedyManyClaude {
            variables: s("CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY"),
            engine: s("claude-code"),
        }),
        Box::new(Note::PrimarySignsInEngine {
            refused: s("a child agent run of claude-code needs a credential"),
            engine: s("claude-code"),
        }),
        Box::new(Note::PrimarySignsInFile {
            refused: s("a child agent run of claude-code needs a credential"),
            engine: s("claude-code"),
        }),
    ]
}

#[cfg(test)]
#[path = "note.test.rs"]
mod tests;
