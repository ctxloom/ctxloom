//! How an engine is run, as the config resolved it (`engines.<engine>.*`,
//! owner rulings 44, 46 and 48): the program, where the engine's home is, where
//! its credential comes from, and which of the caller's variables it is given.
//!
//! Owned and secret-free: a credential is named by its SOURCE (variable names,
//! a file path), never carried as a value, so a `Debug` of these is safe to log.
//! The default is the engine's own: its built-in program, a session home of its
//! own, its built-in credential source and the curated environment.

use crate::engine::Credentials;

/// Where the engine's configuration directory is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionHome {
    /// A directory of the session's own: the user's configuration is never named.
    #[default]
    Session,
    /// The user's real directory (`session_home: host`). Nothing is linked into
    /// it and no hook of the session's is installed in it.
    Host,
}

/// Where the engine's credential comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AuthSetting {
    /// The engine's built-in source ([`Credentials`]).
    #[default]
    Builtin,
    /// The engine needs no credential.
    None,
    /// The human's own login is shared in place; nothing is read from the
    /// environment.
    Login,
    /// Any one of the named variables, and/or a credentials file the human's
    /// primary session alone may use.
    Source {
        env: Vec<String>,
        file: Option<String>,
    },
}

/// How long an ask waits for an answer when the engine's block says no
/// `approval_timeout` (OD-41): 300 seconds, the config's own default.
pub const APPROVAL_TIMEOUT_DEFAULT: std::time::Duration = std::time::Duration::from_secs(300);

/// The resolved `engines.<engine>` settings of one launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineSettings {
    /// The program to run; empty is the engine's own.
    pub command: String,
    pub session_home: SessionHome,
    pub auth: AuthSetting,
    /// The engine's environment as templates (`engines.<e>.env` merged with
    /// the agent's): each entry names the variable the engine receives and
    /// where its value comes from. The whole set is bounded and enumerable
    /// (the container runtime reads it); a `Debug` of it shows names, never a
    /// literal.
    pub env: Vec<env_template::Entry>,
    /// How long an ask of the engine's child waits for an answer
    /// (`engines.<engine>.approval_timeout`, OD-41), read once per launch
    /// (T21); zero is `now`, every ask denied at once (D16).
    pub approval_timeout: std::time::Duration,
    /// The host loopback ports a containerised run may reach
    /// (`network.host_ports`); none keeps the host's loopback closed.
    pub host_ports: Vec<u16>,
}

impl Default for EngineSettings {
    fn default() -> EngineSettings {
        EngineSettings {
            command: String::new(),
            session_home: SessionHome::default(),
            auth: AuthSetting::default(),
            env: Vec::new(),
            approval_timeout: APPROVAL_TIMEOUT_DEFAULT,
            host_ports: Vec::new(),
        }
    }
}

/// Who a run authenticates as, owned: [`Credentials`] met with the configured
/// source and session home.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CredentialPolicy {
    /// Any one of these, set and non-empty, authenticates a CHILD's run.
    pub child_env: Vec<String>,
    /// Any one of these authenticates the human's PRIMARY session.
    pub primary_env: Vec<String>,
    /// The engine's configuration directory under the user's home.
    pub user_dir: String,
    /// The variable that moves [`CredentialPolicy::user_dir`], and the
    /// directory under its value ([`Credentials::user_dir_variable`]).
    pub user_dir_variable: Option<(String, String)>,
    /// The login file's name in a session home, which the primary may share.
    pub login_file: Option<String>,
    /// Where under the session home the login file is linked
    /// ([`Credentials::home_dir`]).
    pub home_dir: String,
    /// How the human signs in when no login is shared ([`Credentials::sign_in`]).
    pub sign_in: String,
    /// A login missing from its default place is nothing to say
    /// ([`Credentials::login_optional`]).
    pub login_optional: bool,
    /// Where the login is never linked ([`Credentials::no_link_on`]).
    pub no_link_on: Vec<String>,
    /// Where a link that cannot be made is a copy ([`Credentials::copy_on`]).
    pub copy_on: Vec<String>,
    /// Where the login file the primary shares is, when the config names it
    /// (`~/` is the caller's home); none is `<home>/<user_dir>/<login_file>`.
    pub login_source: Option<String>,
}

impl From<Credentials> for CredentialPolicy {
    fn from(base: Credentials) -> CredentialPolicy {
        CredentialPolicy {
            child_env: base.child_env.iter().map(ToString::to_string).collect(),
            primary_env: base.primary_env.iter().map(ToString::to_string).collect(),
            user_dir: base.user_dir.to_string(),
            user_dir_variable: base
                .user_dir_variable
                .map(|(variable, dir)| (variable.to_string(), dir.to_string())),
            login_file: base.login_file.map(ToString::to_string),
            home_dir: base.home_dir.to_string(),
            sign_in: base.sign_in.to_string(),
            login_optional: base.login_optional,
            no_link_on: base.no_link_on.iter().map(ToString::to_string).collect(),
            copy_on: base.copy_on.iter().map(ToString::to_string).collect(),
            login_source: None,
        }
    }
}

impl EngineSettings {
    /// The caller's variables the entries read through `env:`, once each, in
    /// order: what a launching client must send the daemon of its environment
    /// for the templates to resolve there.
    pub fn referenced_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for entry in &self.env {
            for name in entry.template.caller_names() {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
        }
        names
    }

    /// The credential policy of `base` under these settings. A child is only
    /// ever satisfied by the environment; the primary may also share a login
    /// file, and not when the engine's home is the host's own.
    pub fn credentials(&self, base: Credentials) -> CredentialPolicy {
        let mut policy = CredentialPolicy::from(base);
        match &self.auth {
            AuthSetting::Builtin => {}
            AuthSetting::None => {
                policy.child_env.clear();
                policy.primary_env.clear();
                policy.login_file = None;
            }
            AuthSetting::Login => {
                policy.child_env.clear();
                policy.primary_env.clear();
            }
            AuthSetting::Source { env, file } => {
                policy.child_env = env.clone();
                policy.primary_env = env.clone();
                match file {
                    Some(path) => policy.login_source = Some(path.clone()),
                    None => policy.login_file = None,
                }
            }
        }
        if self.session_home == SessionHome::Host {
            policy.login_file = None;
            policy.login_source = None;
        }
        policy
    }
}

#[cfg(test)]
#[path = "settings.test.rs"]
mod tests;
