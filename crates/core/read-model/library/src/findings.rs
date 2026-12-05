//! What a read noticed on the way and did not stop for: a profile's parent
//! that is not there, a fragment that did not load, a variable nobody
//! defined. The caller says them (as warnings, with the remedy) and, for the
//! ones that fail a launch, refuses the run unless `--degraded`.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

/// Whether a finding fails a launch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    /// Fatal to a launch (and to its preview) unless `--degraded`; Go's
    /// `strictness.Fail`.
    Fail,
    /// A warning only (Go's `clidiag.Warn`).
    Warn,
}

/// One finding: what kind of thing was wrong, the diagnostic that says it
/// (its code and args, in `locales/en-US/messages.ftl`), and the words and
/// remedy of that diagnostic in en-US, for the layers that carry text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    /// What kind of thing was wrong: `bundle`, `ref`, ...
    pub kind: String,
    /// The finding as a diagnostic: its code and args.
    pub cause: Report,
    /// The cause in en-US.
    pub text: String,
    /// What to do about it (the cause's `-fix` message); empty for none.
    pub remedy: String,
    pub class: Class,
    /// What the finding is about (a bundle's reference), empty for nothing
    /// named: a warning about a thing a failing finding of its kind is also
    /// about says it again, and [`said`] leaves it out.
    pub about: String,
}

/// `d` in this crate's en-US words.
fn in_words(d: &dyn Diagnostic) -> String {
    struct Words<'a>(&'a dyn Diagnostic);
    impl fmt::Display for Words<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            coded_diagnostic::catalog::render(crate::EN_US.1, self.0, f)
        }
    }
    Words(d).to_string()
}

/// The `-fix` message of a finding's cause: its code with the suffix, and
/// the cause's own args.
#[derive(Debug)]
struct FixOf<'a>(&'a Report, String);

impl fmt::Display for FixOf<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for FixOf<'_> {
    fn code(&self) -> &str {
        &self.1
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        self.0.args()
    }
}

impl Finding {
    /// A finding that fails a launch, `cause` saying it and its `-fix` message
    /// what to do.
    pub fn fail(kind: &str, cause: &dyn Diagnostic) -> Finding {
        let cause = Report::of(cause);
        let fix = in_words(&FixOf(&cause, format!("{}-fix", cause.code())));
        Finding {
            kind: kind.to_string(),
            text: in_words(&cause),
            remedy: fix,
            cause,
            class: Class::Fail,
            about: String::new(),
        }
    }

    /// A finding that only warns.
    pub fn warn(kind: &str, cause: &dyn Diagnostic) -> Finding {
        let cause = Report::of(cause);
        Finding {
            kind: kind.to_string(),
            text: in_words(&cause),
            remedy: String::new(),
            cause,
            class: Class::Warn,
            about: String::new(),
        }
    }

    /// The finding, about `subject`.
    #[must_use]
    pub fn about(mut self, subject: impl Into<String>) -> Finding {
        self.about = subject.into();
        self
    }
}

/// What a read found wrong and went on from: each a code of this crate's
/// catalog and its args.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Found {
    /// A fragment that did not load; skipped.
    FragmentNotLoaded { name: String, message: String },
    /// A pinned fragment withheld.
    PinWithheld {
        name: String,
        version: String,
        message: String,
    },
    /// A profile's parent that does not exist, with the profile that is
    /// probably meant.
    ParentMissingSuggest {
        profile: String,
        parent: String,
        suggestion: String,
    },
    /// A profile's parent that does not exist.
    ParentMissing { profile: String, parent: String },
    /// A profile's parent that is not installed.
    ParentNotInstalled { profile: String, parent: String },
    /// A profile's parent that does not load.
    ParentUnreadable {
        profile: String,
        parent: String,
        detail: String,
    },
    /// A bundle that does not load; the servers and hooks it ships are not
    /// applied.
    BundleNotLoaded { reference: String },
    /// A server name two sources declare.
    ServerNameClaimed {
        name: String,
        first: String,
        second: String,
    },
    /// A bundle reference that does not resolve; skipped.
    BundleUnresolved { reference: String, why: String },
    /// A template of a fragment that said something while it was filled in.
    TemplateSaid { message: String, fragment: String },
    /// Two references to one item with identical content.
    DuplicateItem {
        kept: String,
        reference: String,
        identity: String,
    },
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Found {
    fn code(&self) -> &str {
        match self {
            Found::FragmentNotLoaded { .. } => code!("found-fragment-not-loaded"),
            Found::PinWithheld { .. } => code!("found-pin-withheld"),
            Found::ParentMissingSuggest { .. } => code!("found-parent-missing-suggest"),
            Found::ParentMissing { .. } => code!("found-parent-missing"),
            Found::ParentNotInstalled { .. } => code!("found-parent-not-installed"),
            Found::ParentUnreadable { .. } => code!("found-parent-unreadable"),
            Found::BundleNotLoaded { .. } => code!("found-bundle-not-loaded"),
            Found::ServerNameClaimed { .. } => code!("found-server-name-claimed"),
            Found::BundleUnresolved { .. } => code!("found-bundle-unresolved"),
            Found::TemplateSaid { .. } => code!("found-template-said"),
            Found::DuplicateItem { .. } => code!("found-duplicate-item"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Found::FragmentNotLoaded { name, message } => vec![
                ("name", name.as_str().into()),
                ("message", message.as_str().into()),
            ],
            Found::PinWithheld {
                name,
                version,
                message,
            } => vec![
                ("name", name.as_str().into()),
                ("version", version.as_str().into()),
                ("message", message.as_str().into()),
            ],
            Found::ParentMissingSuggest {
                profile,
                parent,
                suggestion,
            } => vec![
                ("profile", profile.as_str().into()),
                ("parent", parent.as_str().into()),
                ("suggestion", suggestion.as_str().into()),
            ],
            Found::ParentMissing { profile, parent }
            | Found::ParentNotInstalled { profile, parent } => {
                vec![
                    ("profile", profile.as_str().into()),
                    ("parent", parent.as_str().into()),
                ]
            }
            Found::ParentUnreadable {
                profile,
                parent,
                detail,
            } => vec![
                ("profile", profile.as_str().into()),
                ("parent", parent.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            Found::BundleNotLoaded { reference } => vec![("reference", reference.as_str().into())],
            Found::ServerNameClaimed {
                name,
                first,
                second,
            } => vec![
                ("name", name.as_str().into()),
                ("first", first.as_str().into()),
                ("second", second.as_str().into()),
            ],
            Found::BundleUnresolved { reference, why } => vec![
                ("reference", reference.as_str().into()),
                ("why", why.as_str().into()),
            ],
            Found::TemplateSaid { message, fragment } => vec![
                ("message", message.as_str().into()),
                ("fragment", fragment.as_str().into()),
            ],
            Found::DuplicateItem {
                kept,
                reference,
                identity,
            } => vec![
                ("kept", kept.as_str().into()),
                ("reference", reference.as_str().into()),
                ("identity", identity.as_str().into()),
            ],
        }
    }
}

/// One value of every finding's cause, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    vec![
        Box::new(Found::FragmentNotLoaded {
            name: s("demo#fragments/a"),
            message: s("not found"),
        }),
        Box::new(Found::PinWithheld {
            name: s("demo#fragments/a"),
            version: s("v1"),
            message: s("not found"),
        }),
        Box::new(Found::ParentMissingSuggest {
            profile: s("dev"),
            parent: s("base"),
            suggestion: s("kit#profiles/base"),
        }),
        Box::new(Found::ParentMissing {
            profile: s("dev"),
            parent: s("base"),
        }),
        Box::new(Found::ParentNotInstalled {
            profile: s("dev"),
            parent: s("kit#profiles/base"),
        }),
        Box::new(Found::ParentUnreadable {
            profile: s("dev"),
            parent: s("base"),
            detail: s("invalid YAML"),
        }),
        Box::new(Found::BundleNotLoaded {
            reference: s("kit"),
        }),
        Box::new(Found::ServerNameClaimed {
            name: s("fs"),
            first: s("kit"),
            second: s("other"),
        }),
        Box::new(Found::BundleUnresolved {
            reference: s("kit"),
            why: s("not installed"),
        }),
        Box::new(Found::TemplateSaid {
            message: s("variable x is not set"),
            fragment: s("demo#fragments/a"),
        }),
        Box::new(Found::DuplicateItem {
            kept: s("a#fragments/x"),
            reference: s("b#fragments/x"),
            identity: s("x"),
        }),
    ]
}

/// The findings worth saying: each but a warning about what a failing
/// finding of its kind is also about (the failure says it).
pub fn said(findings: &[Finding]) -> Vec<&Finding> {
    let failed = |warning: &Finding| {
        findings
            .iter()
            .any(|f| f.class == Class::Fail && f.kind == warning.kind && f.about == warning.about)
    };
    findings
        .iter()
        .filter(|f| f.class == Class::Fail || f.about.is_empty() || !failed(f))
        .collect()
}

#[cfg(test)]
#[path = "findings.test.rs"]
mod tests;
