//! Reads the file that a person writes in the data directory, `config.json`. A role is not a file of it: roles are the `agents:` of the library. Strict: a key
//! that is not known, or a value that is not allowed, is an error that names the file, the key and what it may be. The daemon
//! reads them (the commands ask it), and tests read them the same way, through the same functions.
//!
//! Every shape here is `[inferred]` (plan-b, "Where things come from"); the keys are the plan's.

mod error;
mod settings;

pub use error::ConfigError;
pub use settings::{
    read_settings, trust_project, trust_project_in, trust_project_waiting, Settings,
    TrustedProject, ALLOW_PROMPTS_OFF_ON_HOST, ASK_WAIT, BUILD_FOLDERS, COMPANIONS_LEFT_OUT,
    COMPANIONS_WITHIN, CONTAINER_MEMORY, CONTAINER_OWN_PUBLIC, CONTAINER_PROXIES, CONTAINER_PROXY,
    GIVE_UP_AFTER, GUARDS_ALLOW_LOST_FOR, IGNORED_SIZE, LEAVE_OUT_BY_ROLE, LIBRARY_DIR,
    LONGEST_WAIT, RUNNER_CONNECT_WAIT, STOP_WAIT, TIMES, TITLE_MODEL, TRUST_PROJECTS,
};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let file = || "/data/config.json".to_owned();
    vec![
        Box::new(ConfigError::Unreadable {
            file: file(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(ConfigError::Unwritable {
            file: "/data/config.json".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(ConfigError::NotJson {
            file: file(),
            ext_err_txt: "expected value at line 1".into(),
        }),
        Box::new(ConfigError::BadKey {
            file: file(),
            key: "modle".into(),
            allowed: "program, model".into(),
        }),
        Box::new(ConfigError::BadValue {
            file: file(),
            key: "place".into(),
            allowed: "host, container".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
