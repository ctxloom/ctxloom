//! Which crate a noun on the command line belongs to.
//!
//! Each driving crate declares its nouns; routing reads those declarations,
//! so a noun a crate adds is routable without a second list to edit.

use clap::Command;

/// Who answers a noun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// The container commands.
    Container,
    /// The session and hook commands.
    Sessions,
    /// The setup commands (`init`, `doctor`).
    Setup,
    /// The surface commands.
    Surface,
    /// The remote and dependency commands.
    Deps,
    /// Everything else: the library's.
    Library,
}

/// The nouns each crate declares.
pub(crate) struct Owners {
    container: Vec<String>,
    sessions: Vec<String>,
    setup: Vec<String>,
    surface: Vec<String>,
    deps: Vec<String>,
}

fn names(nouns: Vec<Command>) -> Vec<String> {
    nouns.iter().map(|n| n.get_name().to_string()).collect()
}

impl Owners {
    /// The nouns the driving crates declare.
    pub(crate) fn declared() -> Self {
        Self::from_nouns(
            container_cli::nouns(),
            crate::sessions::nouns(),
            setup_cli::nouns(),
            surface_cli::nouns(),
            deps_cli::nouns(),
        )
    }

    /// Owners from declared nouns, as each crate's `nouns()` returns them.
    pub(crate) fn from_nouns(
        container: Vec<Command>,
        sessions: Vec<Command>,
        setup: Vec<Command>,
        surface: Vec<Command>,
        deps: Vec<Command>,
    ) -> Self {
        Self {
            container: names(container),
            sessions: names(sessions),
            setup: names(setup),
            surface: names(surface),
            deps: names(deps),
        }
    }

    /// The route of `noun`; `bundle_verb` is whether the verb under it is one
    /// the dependency crate adds to the library's `bundle`.
    pub(crate) fn route(&self, noun: &str, bundle_verb: bool) -> Route {
        let has = |list: &Vec<String>| list.iter().any(|n| n == noun);
        if has(&self.container) {
            Route::Container
        } else if has(&self.sessions) {
            Route::Sessions
        } else if has(&self.setup) {
            Route::Setup
        } else if has(&self.surface) {
            Route::Surface
        } else if has(&self.deps) || (noun == "bundle" && bundle_verb) {
            Route::Deps
        } else {
            Route::Library
        }
    }
}

#[cfg(test)]
#[path = "routing.test.rs"]
mod tests;
