use super::*;

/// What is copied into a session home is the allowlist met with what is
/// offered: an unlisted file such as a secret is never copied, and an allowed
/// file that is not offered is skipped.
#[test]
fn the_copy_in_is_the_allowlist_met_with_what_is_offered() {
    let offered = vec![
        "a.json".to_string(),
        "secret".to_string(),
        "b.json".to_string(),
    ];
    let allowed = ["b.json", "a.json", "absent.json"];
    assert_eq!(copy_in(&allowed, &offered), vec!["a.json", "b.json"]);
}

/// A file not on the allowlist, an escaping path, or an empty allowlist copies
/// nothing.
#[test]
fn nothing_is_copied_in_that_is_not_allowed() {
    let offered = vec!["../escape".to_string(), "x".to_string()];
    assert!(copy_in(&["x/y"], &offered).is_empty());
    assert!(copy_in(&[], &offered).is_empty());
}

/// Each turn failure class has its stable lowercase name.
#[test]
fn a_failure_class_is_named() {
    assert_eq!(FailureClass::RateLimited.name(), "rate_limited");
    assert_eq!(FailureClass::CredentialRefused.name(), "credential_refused");
    assert_eq!(FailureClass::EngineError.name(), "engine_error");
    assert_eq!(FailureClass::Interrupted.name(), "interrupted");
}

/// An engine that does not yet support an operation says so with its code,
/// engine and operation args.
#[test]
fn an_engine_that_cannot_yet_says_so_with_its_code() {
    let error = EngineError::NotYet {
        engine: "claude-code".to_string(),
        operation: "drive_interactive".to_string(),
    };
    assert_eq!(
        error.to_string(),
        "run-ports-engine-not-yet engine=claude-code operation=drive_interactive"
    );
}

/// An engine that says nothing of credentials.
struct Plain;

impl Engine for Plain {
    fn name(&self) -> &str {
        "plain"
    }
    fn prepare(&self, _: &PrepareRequest) -> Result<Prepared, EngineError> {
        unreachable!()
    }
    fn drive_turn(&self, _: &TurnRequest) -> Result<crate::TurnCommand, EngineError> {
        unreachable!()
    }
    fn finish_turn(&self, _: &crate::TurnOutput) -> TurnOutcome {
        unreachable!()
    }
    fn drive_interactive(&self, _: &TurnRequest) -> Result<crate::TurnCommand, EngineError> {
        unreachable!()
    }
}

/// An engine that keeps no state of its own in its home does not resume its
/// interactive session (ruling 113).
#[test]
fn an_engine_that_says_nothing_does_not_resume_its_interactive_session() {
    assert!(!Plain.resumes_interactive());
}

/// An engine that says nothing merges into no file of its home, so the launcher
/// reads none for it (ruling 113).
#[test]
fn an_engine_that_says_nothing_merges_into_no_home_file() {
    assert!(Plain.merges().is_empty());
}

/// An engine that says nothing of credentials asks for none: no child or
/// primary variables, no user directory and no login file.
#[test]
fn an_engine_that_says_nothing_asks_for_no_credential() {
    let none = Plain.credentials();
    assert!(none.child_env.is_empty() && none.primary_env.is_empty());
    assert_eq!((none.user_dir, none.login_file), ("", None));
}

/// A turn request is logged by its variables' names alone, every value
/// withheld, so the bearer never reaches a log.
#[test]
fn a_turn_request_renders_its_env_keys_and_never_the_bearer() {
    let request = TurnRequest {
        prompt: "p".to_string(),
        home: "/h".to_string(),
        context_path: "/h/c".to_string(),
        resume: None,
        env: BTreeMap::from([
            ("CTXLOOM_BEARER".to_string(), "run.TOPSECRET".to_string()),
            ("PATH".to_string(), "/bin".to_string()),
        ]),
        user_home: None,
        cwd: None,
        model: String::new(),
        effort: String::new(),
        settings: crate::EngineSettings::default(),
        approval_prompt: true,
    };
    assert_eq!(
        format!("{request:?}"),
        r#"TurnRequest { prompt: "p", home: "/h", context_path: "/h/c", resume: None, env: {"CTXLOOM_BEARER": "<redacted>", "PATH": "<redacted>"}, user_home: None, cwd: None, model: "", effort: "", settings: EngineSettings { command: "", session_home: Session, auth: Builtin, env: [], approval_timeout: 300s, host_ports: [] }, approval_prompt: true }"#
    );
}

/// An engine with nothing to say of a plan advises nothing, a plan with no
/// model included (ruling 168).
#[test]
fn an_engine_that_says_nothing_advises_nothing() {
    assert!(Plain.advise(&crate::Planned::default()).is_empty());
}

/// A session-home file renders by path and size alone, since the user's engine
/// settings may hold a secret in their env (ruling 169).
#[test]
fn a_home_file_renders_its_path_and_never_its_bytes() {
    let file = HomeFile {
        executable: false,
        rel: "settings.json".to_string(),
        bytes: br#"{"env":{"TOKEN":"TOPSECRET"}}"#.to_vec(),
    };
    assert_eq!(
        format!("{file:?}"),
        r#"HomeFile { rel: "settings.json", bytes: "<29 bytes>", executable: false }"#
    );
}

/// The user's own settings render by path and size, or as unread, and what they
/// say never renders (ruling 169).
#[test]
fn the_users_settings_render_their_path_and_never_their_bytes() {
    let read = crate::UserSettings {
        path: "/home/a/.claude/settings.json".to_string(),
        bytes: Some(br#"{"env":{"TOKEN":"TOPSECRET"}}"#.to_vec()),
    };
    assert_eq!(
        format!("{read:?}"),
        r#"UserSettings { path: "/home/a/.claude/settings.json", bytes: "<29 bytes>" }"#
    );
    let unread = crate::UserSettings {
        path: "/p".to_string(),
        bytes: None,
    };
    assert_eq!(
        format!("{unread:?}"),
        r#"UserSettings { path: "/p", bytes: "<unread>" }"#
    );
}

/// A launch's surfaces render by name: a server's environment and header
/// values, which may hold a credential, are never shown.
#[test]
fn launch_surfaces_render_their_names_and_withhold_every_value() {
    let surfaces = crate::LaunchSurfaces(surface_ports::Inputs {
        mcp: vec![surface_ports::McpServer {
            name: "tool".to_string(),
            command: "tool-cmd".to_string(),
            env: [("TOKEN".to_string(), "TOPSECRET".to_string())].into(),
            headers: [("Authorization".to_string(), "Bearer HIDDEN".to_string())].into(),
            ..Default::default()
        }],
        deny_tools: vec!["Bash".to_string()],
        ..Default::default()
    });
    let shown = format!("{surfaces:?}");
    assert!(shown.contains("tool") && shown.contains("Bash"), "{shown}");
    assert!(
        !shown.contains("TOPSECRET") && !shown.contains("HIDDEN"),
        "{shown}"
    );
}

/// An engine that declares nothing offers its own name and the none
/// authentication type.
#[test]
fn test_an_engine_that_declares_nothing_offers_its_name_and_the_none_type() {
    let declared = Plain.declared();
    assert_eq!(declared.name, "plain");
    assert_eq!(declared.auth_types, ["none"]);
}

/// The governed variables are the child's and the primary's credential names, each once, in order; an engine with none governs none.
#[test]
fn test_the_governed_env_is_every_credential_variable_once() {
    let base = Credentials {
        child_env: &["A", "B"],
        primary_env: &["B", "C"],
        ..Credentials::NONE
    };
    assert_eq!(base.governed_env(), ["A", "B", "C"]);
    assert!(Credentials::NONE.governed_env().is_empty());
}
