//! Why a runtime or a dev container cannot be used, in words that say what to change.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RulesError {
    /// Neither podman nor docker is installed.
    NoRuntime,
    /// Runtimes are installed, and none answers.
    NoRuntimeAnswers { runtimes: String },
    /// The runtime that answers runs with administrator's rights: its wall has not been tried.
    RuntimeWithRights { runtime: String },
    /// The dev container's file cannot be read as one.
    DevcontainerUnreadable { why: String },
    /// The dev container is made of services (compose), which ctxloom does not take.
    DevcontainerServices { found: String },
    /// The dev container names neither a Dockerfile nor an image.
    DevcontainerNoImage { found: String },
    /// A file of the dev container lies outside the project.
    DevcontainerOutside { path: String },
    /// A site that a list names is no name of a site.
    SiteInvalid { site: String },
    /// A list of sites that names none.
    SitesEmpty,
    /// The pool that ctxloom takes its networks' ranges from has no two free ranges.
    NoFreeRange,
    /// An address that the person gave for the machine is no IPv4 address.
    AddressInvalid { text: String },
}

impl fmt::Display for RulesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RulesError {}

impl Diagnostic for RulesError {
    fn code(&self) -> &str {
        match self {
            RulesError::NoRuntime => code!("no-runtime"),
            RulesError::NoRuntimeAnswers { .. } => code!("no-runtime-answers"),
            RulesError::RuntimeWithRights { .. } => code!("runtime-with-rights"),
            RulesError::DevcontainerUnreadable { .. } => code!("devcontainer-unreadable"),
            RulesError::DevcontainerServices { .. } => code!("devcontainer-services"),
            RulesError::DevcontainerNoImage { .. } => code!("devcontainer-no-image"),
            RulesError::DevcontainerOutside { .. } => code!("devcontainer-outside"),
            RulesError::SiteInvalid { .. } => code!("site-invalid"),
            RulesError::SitesEmpty => code!("sites-empty"),
            RulesError::NoFreeRange => code!("no-free-range"),
            RulesError::AddressInvalid { .. } => code!("address-invalid"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RulesError::NoRuntime => vec![],
            RulesError::NoRuntimeAnswers { runtimes } => {
                vec![("runtimes", runtimes.as_str().into())]
            }
            RulesError::RuntimeWithRights { runtime } => vec![("runtime", runtime.as_str().into())],
            RulesError::DevcontainerUnreadable { why } => vec![("why", why.as_str().into())],
            RulesError::DevcontainerServices { found }
            | RulesError::DevcontainerNoImage { found } => {
                vec![("found", found.as_str().into())]
            }
            RulesError::DevcontainerOutside { path } => vec![("path", path.as_str().into())],
            RulesError::SiteInvalid { site } => vec![("site", site.as_str().into())],
            RulesError::SitesEmpty | RulesError::NoFreeRange => vec![],
            RulesError::AddressInvalid { text } => vec![("text", text.as_str().into())],
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(RulesError::NoRuntime),
        Box::new(RulesError::NoRuntimeAnswers {
            runtimes: "podman, docker".into(),
        }),
        Box::new(RulesError::RuntimeWithRights {
            runtime: "docker".into(),
        }),
        Box::new(RulesError::DevcontainerUnreadable {
            why: "expected value at line 1".into(),
        }),
        Box::new(RulesError::DevcontainerServices {
            found: "dockerComposeFile: docker-compose.yml; service: app".into(),
        }),
        Box::new(RulesError::DevcontainerNoImage {
            found: "features, name".into(),
        }),
        Box::new(RulesError::DevcontainerOutside {
            path: "../../etc/Dockerfile".into(),
        }),
        Box::new(RulesError::SiteInvalid {
            site: "http://crates.io".into(),
        }),
        Box::new(RulesError::SitesEmpty),
        Box::new(RulesError::NoFreeRange),
        Box::new(RulesError::AddressInvalid {
            text: "router".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
