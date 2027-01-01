//! What an engine and its launcher need from outside, free of angzarr: the
//! credential [`Token`] and its [`TokenDigest`], the launch ports
//! ([`RunnerLauncher`], [`Engine`]), and the child-engine port
//! ([`ChildEngine`], a long-lived child conversed with through its
//! [`ChildControl`]), with the environment, the hook's endpoint and the
//! terminal wake they are written over.
//!
//! The crate reaches no angzarr crate, through any chain of dependencies
//! (the acceptance suite's `workspace` tests), so a runner built beside angzarr reuses it.
//! `run-ports` re-exports all of it, so its callers do not change.
//!
//! Every error's code begins `run-ports-`, the crate these modules were
//! written in: a code is a stable name that catalogs, clients and tests spell,
//! and the messages are in this crate's catalog ([`EN_US`]) under it.

/// This crate's en-US messages, named by the prefix its codes begin with
/// (`run-ports`), not by the crate: a code is looked up in the catalog of the
/// name it begins with.
pub const EN_US: (&str, &str) = ("run-ports", include_str!("../locales/en-US/messages.ftl"));

/// A code of an error in this crate: `run-ports-` and the suffix, as the
/// error was named before it moved here. Not `coded_diagnostic::code!`, which
/// would build it from this crate's name.
macro_rules! run_ports_code {
    ($suffix:literal) => {
        concat!("run-ports-", $suffix)
    };
}

mod agent_program;
mod argv;
mod brings;
mod child;
mod conversation;
mod engine;
mod env_apply;
#[cfg(any(test, feature = "test-support"))]
mod fake_program;
mod future;
mod hook;
mod host;
mod launch;
mod launcher;
mod mode;
mod model;
mod native_env;
mod permit;
mod process;
mod program;
mod project_switch;
mod running;
#[cfg(any(test, feature = "test-support"))]
mod scripted;
mod settings;
mod tls;
mod token;
mod tool_homes;
mod version;
mod wake;

pub use agent_program::{
    Adapter, AgentProgram, GuidanceHook, Heard, Lent, Program, ProgramImage, ProtectedFile,
};
pub use argv::{check_command_line, CommandTooLong, Measure, MAX_ARG_STRLEN, WINDOWS_COMMAND_LINE};
pub use brings::{
    judge_guards, Answer, AuthoredHook, Brings, Carried, GuardLost, GuardVerdict, ItemKind, Named,
    NotGiven, Reason, Verdict,
};
pub use child::{
    ChildControl, ChildEngine, ChildError, ChildObservation, ChildPermissions, ChildSpec, Ended,
    NativeTool, StartedChild, TurnWord,
};
// What an engine declares for the config (`Engine::declared`), re-exported so a driven adapter names it without reaching the domain.
pub use conversation::{
    ConversationAt, Conversations, HeldGuidance, Holding, LaunchVariables, Looked,
};
pub use declared_engines::{Declared, DeclaredEngine};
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
#[cfg(any(test, feature = "test-support"))]
pub use fake_program::FakeProgram;
pub use future::BoxFuture;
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
pub use launch::{
    Launch, LaunchAt, LaunchKind, SecretFile, Stdio, StopPolicy, STOP_GRACE, STOP_SIGNAL,
};
pub use launcher::{
    Exit, LaunchEvent, LaunchFailure, Limits, Parks, RunnerLauncher, Running, TurnCommand,
    TurnLaunch, TurnOutput,
};
pub use mode::Mode;
pub use model::{Model, ModelFailure};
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
pub use project_switch::{NoProjectSwitch, ProjectSwitch};
pub use running::{CannotTell, Leftover, RunningAgents};
#[cfg(any(test, feature = "test-support"))]
pub use scripted::{scripted_process, Handing, Peer, SCRIPTED_PID};
pub use settings::{
    AuthSetting, CredentialPolicy, EngineSettings, SessionHome, APPROVAL_TIMEOUT_DEFAULT,
};
pub use tls::{
    cert_from_env_value, cert_from_environment, cert_to_env_value, CertError, PublicCert,
};
pub use token::{Token, TokenDigest, TokenSource};
pub use tool_homes::{tool_homes, CARGO_HOME, NPM_CACHE, RUSTUP_HOME, TOOL_HOME_VARIABLES};
pub use version::newer;
pub use wake::{feed_of, TerminalWake};

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples = hook::diagnostic_samples();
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
    samples.extend(brings::diagnostic_samples());
    samples.extend(project_switch::diagnostic_samples());
    samples.extend(tls::diagnostic_samples());
    samples.extend(child::diagnostic_samples());
    samples.extend(process::diagnostic_samples());
    samples.extend(running::diagnostic_samples());
    samples.push(Box::new(ModelFailure::UsageLimit { lifts_at: None }));
    samples.push(Box::new(ModelFailure::NoLogin));
    samples.push(Box::new(ModelFailure::Failed {
        why: "the program timed out".to_string(),
    }));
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
    samples
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
