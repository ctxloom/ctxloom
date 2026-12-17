//! ctxloom's wiring for the command line: the CLI's composition, a CLIENT of
//! the daemon. What it shares with the daemon (the [`Wiring`], the ports over
//! their default adapters, the daemon contract) is `ctxloom-compose`'s, below
//! both halves and re-exported here, so a path through `ctxloom_wiring` still
//! names it; what is the command line's (the nouns, their services,
//! `deck`) is here.

pub mod commands;
pub mod daemon;
pub mod deck;
pub mod interview;
pub mod isolation;
pub mod keys;
pub mod library;
mod library_migrate;
pub mod mcp;
pub(crate) mod routing;
pub mod sessions;
mod station;
#[cfg(feature = "test-support")]
pub mod test_commands;

pub use ctxloom_compose::{
    capture, checkout, compose, error, frontend, frontend_asks, hook_asks, hook_input,
    hook_library, hook_messages, library_build, oneshot, process_env, program, rebind, root_flag,
    setup, signals, sweep_config,
};
pub use ctxloom_compose::{
    checkout_file, checkout_harp, checkout_tree, daemon_sink, engines, fresh_project_harps,
    mint_checkout_harp, registry, run_id, session_harp, Deadline, EdgeSink, HoldingRecording,
    HookReach, HookRecording, HookSink, LibError, Minting, ProcessEnv, RunIds, SessionIds,
    SweepSettings, Unreachable, Wiring, PROJECT_MARKER,
};
#[cfg(feature = "test-support")]
pub use ctxloom_compose::{store_verb, test_error};

/// One value of every diagnostic of the shared composition and of this
/// crate's `ctxloom daemon stop`.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut all = ctxloom_compose::diagnostic_samples();
    all.extend(daemon::stop_error::samples());
    all.extend(daemon::broker_error::samples());
    all.push(Box::new(RootOverridden {
        ctxloom_root: "/work/a".to_string(),
        cwd_repository: "/work/b".to_string(),
    }));
    all
}
pub use commands::{Commands, Hooks};

/// The working directory is in another repository than `CTXLOOM_ROOT`'s: it
/// resolves from itself (owner ruling 2026-11-29), and the answer says so,
/// naming both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootOverridden {
    pub ctxloom_root: String,
    pub cwd_repository: String,
}

impl std::fmt::Display for RootOverridden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl coded_diagnostic::Diagnostic for RootOverridden {
    fn code(&self) -> &str {
        coded_diagnostic::code!("root-overridden")
    }

    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        vec![
            ("ctxloom_root", self.ctxloom_root.as_str().into()),
            ("cwd_repository", self.cwd_repository.as_str().into()),
        ]
    }

    fn severity(&self) -> coded_diagnostic::Severity {
        coded_diagnostic::Severity::Warn
    }
}
#[cfg(feature = "test-support")]
pub use ctxloom_compose::{SeedArgs, StoreTest, StoreVerb, TestError};
pub use library::LibraryCommands;
#[cfg(feature = "test-support")]
pub use test_commands::Samples;

/// This crate's en-US messages (`ctxloom daemon stop`'s).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// Every catalog the binary's diagnostics are rendered from: the shared
/// composition's (angzarr's, the platform's, the adapters' and use cases'),
/// the CLI's own and its frontends'.
pub fn catalog_sources() -> Vec<presentation::Source> {
    let mut sources = ctxloom_compose::catalog_sources();
    sources.extend([
        EN_US,
        mcp_server::EN_US,
        container_cli::EN_US,
        key_cli::EN_US,
        station_cli::EN_US,
        run_cli::EN_US,
        ctxloom_cli::EN_US,
        ctxloom_presentation::EN_US,
        session_cli::EN_US,
        hook_cli::EN_US,
        setup_cli::EN_US,
    ]);
    sources
}

#[cfg(any(test, feature = "test-support"))]
#[path = "fixtures.test.rs"]
pub mod fixtures;
