//! The ports of the run core (S5): the credential [`Token`] and its
//! [`TokenDigest`] (D29), the [`TokenSource`] that mints one, the [`Edge`] the
//! core is served through (the exposure seam, `App::serve_in`, as a port), and
//! the run launch ports (step 1b-i): [`RunnerLauncher`], [`Engine`] and
//! [`SessionRecords`]; and the child-engine port (D15, D23): [`ChildEngine`],
//! a long-lived child conversed with through its [`ChildControl`].
//!
//! `Arrival` and `Unserved` are this crate's own, not angzarr-embedded-host's:
//! the host brings a gRPC stack and process supervision, which the core must
//! not link. The driven adapter `embedded-edge` converts (review question 6).

mod argv;
mod bind;
mod child;
mod closed;
mod discovery;
mod edge;
mod engine;
mod env_apply;
mod future;
mod git;
mod give_up;
mod held;
mod hook;
mod host;
mod infrastructure;
mod launch;
mod launcher;
mod lease;
mod login;
mod native_env;
mod permit;
mod process;
mod program;
mod records;
#[cfg(any(test, feature = "test-support"))]
mod scripted;
mod sealing;
mod session_hold;
mod settings;
mod sink;
mod tls;
mod token;
mod tool_homes;
mod user_files;
mod version;
mod wake;

pub use argv::{check_command_line, CommandTooLong, Measure, MAX_ARG_STRLEN, WINDOWS_COMMAND_LINE};
pub use bind::BindPlan;
pub use child::{
    ChildControl, ChildEngine, ChildError, ChildObservation, ChildPermissions, ChildSpec, Ended,
    NativeTool, StartedChild,
};
pub use closed::{is_closed, since_closed};
// What an engine declares for the config (`Engine::declared`), re-exported so a driven adapter names it without reaching the domain.
pub use declared_engines::{Declared, DeclaredEngine};
pub use discovery::{
    DaemonExtra, Discovery, DiscoveryError, DAEMON_CERT_LIFETIME_SECONDS, DAEMON_DIR,
    DAEMON_LOCK_FILE, DISCOVERY_FILE, DISCOVERY_FORMAT,
};
pub use edge::{delivery_of, widen, Arrival, Book, Edge, Input, SyncAnswered, Unserved};
pub use engine::{
    copy_in, Advice, Credentials, Engine, EngineError, FailureClass, HomeFile, LaunchSurfaces,
    LeftOut, Planned, PrepareRequest, Prepared, ServerWithheld, TurnOutcome, TurnRequest,
    UserSettings, DATA_DIR_VARIABLE, LIFELINE_VARIABLE, ROOT_VARIABLE,
};
pub use env_apply::{apply_env, Dotenv, Ignored, ProjectDotenv};
/// The engine environment's template vocabulary, for the adapters that hold
/// settings and may see ports alone.
pub use env_template::{
    Ctx as EnvCtx, Entry as EnvEntry, Template as EnvTemplate, World as EnvWorld,
};
pub use future::BoxFuture;
pub use git::{git_config, GitUser, GIT_CONFIG_FILE};
pub use give_up::{GiveUp, GIVE_UP_FORMAT};
pub use held::{
    up_to_date, Batch, Bound, Fate, GapWhy, Held, HeldBody, HeldCommand, HeldEntry, HeldFact,
    HeldFacts, HeldGap, HoldError, HoldSummary, Settle, Settled, APPEND_WAIT, GAP_SLACK, HELD_DIR,
    HOME_BOUND, SESSION_BOUND,
};
pub use hook::{
    endpoint_url, hook_environment, name_the_run, parse_endpoint, Bearer, BearerError, Dial,
    EndpointError, HolderId, HolderKind, RedactedEnv, BEARER_VARIABLE, DELEGATION_LIMIT_VARIABLE,
    ENDPOINT_VARIABLE, HOOK_VARIABLES, INCARNATION_VARIABLE, LISTENER_VARIABLES, RUN_VARIABLE,
    SESSION_VARIABLE, TLS_CERT_VARIABLE,
};
pub use host::{
    is_absolute, search_path_led_by, search_path_separator, session_profile, WINDOWS,
    WINDOWS_PROFILE_VARIABLES, WINDOWS_STARTUP_VARIABLES,
};
pub use infrastructure::{is_mendable, Code, Infrastructure, CANCELLED, DIAGNOSED};
pub use launch::{
    Launch, LaunchAt, LaunchKind, SecretFile, Stdio, StopPolicy, STOP_GRACE, STOP_SIGNAL,
};
pub use launcher::{
    Exit, LaunchEvent, LaunchFailure, Limits, Parks, RunnerLauncher, Running, TurnCommand,
    TurnLaunch, TurnOutput,
};
pub use lease::{
    lease_seconds, renew_every, LEASE_SECONDS, RENEWALS_PER_LEASE, TEST_LEASE_VARIABLE,
};
pub use login::{LinkState, LoginLinks};
pub use native_env::{
    handed_on, native_names, native_references, without_governed, Spelling, Withheld,
};
pub use permit::{
    carried, carriers_for, credential_set, launcher_environment, owned_names, CARRIER_PREFIX,
};
#[cfg(any(test, feature = "test-support"))]
pub use process::NeverStarted;
pub use process::{PipedProcess, ProcessControl, ProcessError, Waited};
pub use program::{check_batch_arguments, is_batch_file, BatchArguments, ProgramNotFound};
pub use records::{check_rel, RecordsError, SessionRecords};
#[cfg(any(test, feature = "test-support"))]
pub use scripted::{scripted_process, Handing, Peer, SCRIPTED_PID};
#[cfg(any(test, feature = "test-support"))]
pub use sealing::TestSealing;
pub use sealing::{
    KeyInfo, KeySet, KeysSeen, ProjectEvidence, ProjectFacts, ProjectSecrets, Sealer, Sealing,
    SealingError,
};
pub use session_hold::{HeldLock, LockError, SessionHeld, SessionLock};
pub use settings::{
    AuthSetting, CredentialPolicy, EngineSettings, SessionHome, APPROVAL_TIMEOUT_DEFAULT,
};
pub use sink::{CommandSink, Delivery, FactSink, NO_SUCH_SESSION};
pub use tls::{
    cert_from_env_value, cert_from_environment, cert_to_env_value, CertError, CertNames, PublicCert,
};
pub use token::{Token, TokenDigest, TokenSource};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);
pub use tool_homes::{tool_homes, CARGO_HOME, NPM_CACHE, RUSTUP_HOME, TOOL_HOME_VARIABLES};
pub use user_files::{SettingsFile, SettingsFileKind, SettingsFiles};
pub use version::newer;
pub use wake::{
    feed_of, wake_line, wake_nonce, wake_of, TerminalWake, NONCE_DIGITS, RUN_CLIENT_VARIABLE,
};

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples = held::diagnostic_samples();
    samples.extend(sealing::diagnostic_samples());
    samples.extend(hook::diagnostic_samples());
    samples.push(Box::new(CommandTooLong {
        os: "windows".to_string(),
        measure: Measure::CommandLine,
        length: 40_000,
        limit: WINDOWS_COMMAND_LINE,
    }));
    samples.push(Box::new(ProgramNotFound {
        program: "claude".to_string(),
        names: vec!["claude.exe".to_string(), "claude.cmd".to_string()],
        dirs: vec![r"C:\Users\a\bin".to_string()],
    }));
    samples.push(Box::new(ProgramNotFound {
        program: "claude".to_string(),
        names: vec!["claude".to_string()],
        dirs: Vec::new(),
    }));
    samples.push(Box::new(BatchArguments {
        program: r"C:\Users\a\AppData\Roaming\npm\claude.cmd".to_string(),
    }));
    samples.extend(tls::diagnostic_samples());
    samples.extend(child::diagnostic_samples());
    samples.extend(process::diagnostic_samples());
    samples.push(Box::new(EngineError::NotYet {
        engine: "claude-code".to_string(),
        operation: "drive_interactive".to_string(),
    }));
    samples.push(Box::new(EngineError::UnknownEffort {
        engine: "claude-code".to_string(),
        level: "extreme".to_string(),
        known: "low, medium, high".to_string(),
    }));
    samples.push(Box::new(EngineError::NoHostHome {
        engine: "claude-code".to_string(),
    }));
    samples.push(Box::new(EngineError::BadPermissions {
        engine: "claude-code".to_string(),
        ext_err_txt: "expected value at line 1".to_string(),
    }));
    samples.push(Box::new(EngineError::CannotCarry {
        engine: "claude-code".to_string(),
        ext_err_txt: "it has no \"browser\" tool".to_string(),
    }));
    samples.push(Box::new(RecordsError::BadPath {
        rel: "..".to_string(),
    }));
    samples.push(Box::new(RecordsError::Io {
        harp: "h".to_string(),
        rel: "r".to_string(),
        ext_err_txt: "denied".to_string(),
    }));
    samples
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
