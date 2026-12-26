use super::*;

const CLAUDE: Credentials = Credentials {
    child_env: &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
    primary_env: &[
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
    ],
    user_dir: ".claude",
    login_file: Some(".credentials.json"),
    sign_in: "sign in with /login",
    ..Credentials::NONE
};

/// opencode's shape (ruling 69): its login is in its data directory, which the
/// session home relocates, and `XDG_DATA_HOME` moves the user's.
const OPENCODE: Credentials = Credentials {
    user_dir: ".local/share/opencode",
    user_dir_variable: Some(("XDG_DATA_HOME", "opencode")),
    login_file: Some("auth.json"),
    home_dir: "xdg/data/opencode",
    sign_in: "run `opencode auth login`",
    login_optional: true,
    ..Credentials::NONE
};

fn names(of: &[&str]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

fn with(auth: AuthSetting, session_home: SessionHome) -> EngineSettings {
    EngineSettings {
        auth,
        session_home,
        ..EngineSettings::default()
    }
}

/// With no auth configured, the policy is the engine's own credentials.
#[test]
fn nothing_configured_is_the_engines_own_credentials() {
    let policy = EngineSettings::default().credentials(CLAUDE);
    assert_eq!(policy, CredentialPolicy::from(CLAUDE));
    assert_eq!(
        policy.child_env,
        names(&["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"])
    );
    assert_eq!(policy.login_file.as_deref(), Some(".credentials.json"));
    assert_eq!(policy.login_source, None);
}

/// A configured env source is what authenticates both a child and the primary,
/// replacing the engine's built-in names, and names no login file.
#[test]
fn a_configured_env_source_is_what_authenticates_a_child_and_the_primary() {
    let source = AuthSetting::Source {
        env: names(&["ACME_TOKEN"]),
        file: None,
    };
    let policy = with(source, SessionHome::Session).credentials(CLAUDE);
    assert_eq!(policy.child_env, names(&["ACME_TOKEN"]));
    // ANTHROPIC_AUTH_TOKEN is the built-in primary's; a source names its own.
    assert_eq!(policy.primary_env, names(&["ACME_TOKEN"]));
    // The source names no file: the primary shares no login.
    assert_eq!(policy.login_file, None);
}

/// A configured source file is the primary's login and is never given to a
/// child.
#[test]
fn a_source_file_is_the_primarys_login_and_never_a_childs() {
    let source = AuthSetting::Source {
        env: names(&["ACME_TOKEN"]),
        file: Some("~/.acme/creds.json".to_string()),
    };
    let policy = with(source, SessionHome::Session).credentials(CLAUDE);
    assert_eq!(policy.child_env, names(&["ACME_TOKEN"]));
    assert_eq!(policy.login_file.as_deref(), Some(".credentials.json"));
    assert_eq!(policy.login_source.as_deref(), Some("~/.acme/creds.json"));
}

/// A file-only source asks neither a child nor the primary for any environment
/// variable.
#[test]
fn a_file_only_source_asks_a_child_for_nothing_it_can_be_given() {
    let source = AuthSetting::Source {
        env: Vec::new(),
        file: Some("/x/creds.json".to_string()),
    };
    let policy = with(source, SessionHome::Session).credentials(CLAUDE);
    assert!(policy.child_env.is_empty());
    assert!(policy.primary_env.is_empty());
}

/// Auth set to none needs no credential and shares no login.
#[test]
fn none_needs_no_credential_and_shares_no_login() {
    let policy = with(AuthSetting::None, SessionHome::Session).credentials(CLAUDE);
    assert!(policy.child_env.is_empty() && policy.primary_env.is_empty());
    assert_eq!(policy.login_file, None);
}

/// Auth set to login shares the user's login and asks for no environment
/// variable.
#[test]
fn login_shares_the_login_whatever_the_environment_holds() {
    let policy = with(AuthSetting::Login, SessionHome::Session).credentials(CLAUDE);
    assert!(policy.child_env.is_empty() && policy.primary_env.is_empty());
    assert_eq!(policy.login_file.as_deref(), Some(".credentials.json"));
    assert_eq!(policy.login_source, None);
}

/// With the host's own home as the session home, the host has its own login and
/// nothing is linked into it.
#[test]
fn the_hosts_own_home_has_its_own_login_and_nothing_is_linked_into_it() {
    let policy = with(AuthSetting::Builtin, SessionHome::Host).credentials(CLAUDE);
    assert_eq!(policy.login_file, None);
    assert_eq!(
        policy.child_env,
        names(&["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"])
    );
}

/// The credential policy carries where the login is in the user's home and the
/// session home and what to say without one, as the engine said them (ruling
/// 69).
#[test]
fn the_policy_carries_where_the_login_is_and_how_to_sign_in() {
    let policy = EngineSettings::default().credentials(OPENCODE);
    assert_eq!(policy.user_dir, ".local/share/opencode");
    assert_eq!(
        policy.user_dir_variable,
        Some(("XDG_DATA_HOME".to_string(), "opencode".to_string()))
    );
    assert_eq!(policy.login_file.as_deref(), Some("auth.json"));
    assert_eq!(policy.home_dir, "xdg/data/opencode");
    assert_eq!(policy.sign_in, "run `opencode auth login`");
    assert!(policy.login_optional);
    let claude = CredentialPolicy::from(CLAUDE);
    assert_eq!(
        (claude.home_dir.as_str(), claude.user_dir_variable),
        ("", None)
    );
    assert!(!claude.login_optional);
    // The host's own home: nothing is linked, whatever the engine.
    let host = with(AuthSetting::Builtin, SessionHome::Host).credentials(OPENCODE);
    assert_eq!(host.login_file, None);
}

/// The NONE credentials constant equals the derived default, so struct updates
/// from it agree with Default.
#[test]
fn credentials_none_is_the_default() {
    assert_eq!(Credentials::NONE, Credentials::default());
}

/// Engine settings render names and paths only, never a credential value.
#[test]
fn settings_render_names_and_paths_only() {
    let settings = EngineSettings {
        command: "/opt/claude".to_string(),
        auth: AuthSetting::Source {
            env: names(&["ACME_TOKEN"]),
            file: Some("/x/c.json".to_string()),
        },
        ..EngineSettings::default()
    };
    assert_eq!(
        format!("{settings:?}"),
        r#"EngineSettings { command: "/opt/claude", session_home: Session, auth: Source { env: ["ACME_TOKEN"], file: Some("/x/c.json") }, env: [], approval_timeout: 300s, host_ports: [] }"#
    );
}

/// By default an engine waits 300 seconds for an answer to an ask, as the
/// config's default does, and the rest of the default is empty or built in
/// (OD-41).
#[test]
fn test_the_default_settings_wait_five_minutes_for_an_answer() {
    let settings = EngineSettings::default();
    assert_eq!(
        settings.approval_timeout,
        std::time::Duration::from_secs(300)
    );
    assert_eq!(
        APPROVAL_TIMEOUT_DEFAULT,
        std::time::Duration::from_secs(300)
    );
    assert_eq!(settings.command, "");
    assert_eq!(settings.session_home, SessionHome::Session);
    assert_eq!(settings.auth, AuthSetting::Builtin);
    assert!(settings.env.is_empty());
}
