use std::collections::BTreeMap;

use coded_diagnostic::Diagnostic;

use agent_feed_port::FeedError;

use crate::{ChildError, ChildPermissions, ChildSpec, EngineError, EngineSettings};

fn spec() -> ChildSpec {
    ChildSpec {
        home: "/p/.ctxloom/sessions/h/home".to_string(),
        context_path: "/p/.ctxloom/sessions/h/home/ctxloom-context.md".to_string(),
        env: BTreeMap::from([(
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            "fixture-secret".to_string(),
        )]),
        user_home: None,
        cwd: Some("/p".to_string()),
        model: String::new(),
        effort: String::new(),
        settings: EngineSettings::default(),
        resume: None,
        session_id: None,
        permissions: ChildPermissions::default(),
    }
}

/// A child spec logs its environment by variable name alone, never a value.
#[test]
fn a_spec_logs_its_environment_by_name_alone() {
    let logged = format!("{:?}", spec());
    assert!(logged.contains("CLAUDE_CODE_OAUTH_TOKEN"), "{logged}");
    assert!(!logged.contains("fixture-secret"), "{logged}");
    assert!(logged.contains("/p/.ctxloom/sessions/h/home"), "{logged}");
}

/// An engine error carried through a child error keeps its own code, args and
/// message.
#[test]
fn an_engine_error_keeps_its_own_code_and_words() {
    let error = ChildError::from(EngineError::NoHostHome {
        engine: "claude-code".to_string(),
    });
    assert_eq!(error.code(), "run-ports-engine-no-host-home");
    assert_eq!(error.args().len(), 1);
    assert_eq!(
        error.to_string(),
        EngineError::NoHostHome {
            engine: "claude-code".to_string()
        }
        .to_string()
    );
}

/// The child errors have codes of their own, which the crate samples.
#[test]
fn the_child_errors_have_codes_of_their_own() {
    let codes: Vec<String> = super::diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        vec![
            "run-ports-child-not-started",
            "run-ports-child-session-mismatch"
        ]
    );
}

/// An engine that named another session than the one ctxloom set or resumed
/// is a coded error naming both ids, and it is deterministic: the same start
/// would name the same session.
#[test]
fn a_session_mismatch_names_the_id_set_and_the_id_the_engine_named() {
    let error = ChildError::SessionMismatch {
        expected: "X".to_string(),
        named: "Y".to_string(),
    };
    assert_eq!(error.code(), "run-ports-child-session-mismatch");
    let args: Vec<(&str, String)> = error
        .args()
        .into_iter()
        .map(|(name, value)| (name, format!("{value:?}")))
        .collect();
    assert_eq!(args.len(), 2, "{args:?}");
    assert!(error.to_string().contains('X') && error.to_string().contains('Y'));
}

/// A spawn failure names the program and the system's error text, and a feed
/// error carries its own text.
#[test]
fn a_spawn_failure_names_the_program_and_the_system_text() {
    let error = ChildError::NotStarted {
        program: "claude".to_string(),
        deterministic: true,
        ext_err_txt: "No such file or directory (os error 2)".to_string(),
    };
    let names: Vec<&str> = error.args().iter().map(|(name, _)| *name).collect();
    assert_eq!(names, vec!["program", "ext_err_txt"]);
    assert!(error.to_string().contains("claude"), "{error}");
    assert!(ChildError::Feed(FeedError::Closed).args().is_empty());
    let io = ChildError::Feed(FeedError::Io {
        ext_err_txt: "Broken pipe".to_string(),
    });
    assert!(io.to_string().contains("Broken pipe"), "{io}");
}

/// A child's permissions default to refusing what it is asked unless the grant
/// allows.
#[test]
fn a_child_refuses_what_it_is_asked_unless_allowed() {
    assert_eq!(ChildPermissions::default(), ChildPermissions::Refuse);
    assert!(format!("{:?}", spec()).contains("permissions: Refuse"));
}

/// An engine that overrides nothing of a child's permissions.
struct Bare;

impl crate::ChildEngine for Bare {
    fn command(&self, _: &ChildSpec) -> Result<crate::TurnCommand, ChildError> {
        unreachable!("not started")
    }

    fn stdio(&self) -> crate::Stdio {
        crate::Stdio::StreamJson
    }

    fn deliveries(&self) -> &'static [agent_feed_port::MessageDelivery] {
        &[agent_feed_port::MessageDelivery::Wake]
    }

    fn start(
        &self,
        _: &ChildSpec,
        _: &crate::Launch,
        _: &dyn crate::RunnerLauncher,
    ) -> Result<crate::StartedChild, ChildError> {
        unreachable!("not started")
    }
}

/// An engine with no tool of its own to deny hands the agent's permissions
/// document on unchanged, whatever its grant denies.
#[test]
fn an_engine_with_no_tools_to_deny_hands_the_document_on_as_it_is() {
    use crate::{ChildEngine as _, NativeTool};
    let denied = [NativeTool::Subagents, NativeTool::NativeMessaging];
    assert_eq!(Bare.permissions_document(None, &denied), None);
    assert_eq!(
        Bare.permissions_document(Some(r#"{"deny":["Bash"]}"#), &denied)
            .as_deref(),
        Some(r#"{"deny":["Bash"]}"#)
    );
}
