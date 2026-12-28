//! The question to the model: what its program is started with, what it is given, and what is made of what it says.

use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use test_dir::TestDir;

use super::*;

fn env(dir: &TestDir, vars: &[(&str, &str)]) -> EnvSnapshot {
    EnvSnapshot::of(vars.iter().copied()).with_temp_dir(dir.path().join("tmp"))
}

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"))
}

/// A stand-in `claude` in `dir` that writes what it was given next to itself (`args`, `stdin`, `login`, `home`) and says `says`.
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a program to its own directory"
)]
fn stand_in(dir: &TestDir, says: &str) -> String {
    let path = dir.path().join("claude");
    let script = format!(
        "#!/bin/sh\nd=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$d/args\"\ncat > \"$d/stdin\"\nprintf '%s' \"$CLAUDE_CODE_OAUTH_TOKEN\" > \"$d/login\"\nprintf '%s' \"$HOME\" > \"$d/home\"\npwd > \"$d/cwd\"\nenv | cut -d= -f1 | sort > \"$d/names\"\ncat <<'END'\n{says}\nEND\n"
    );
    std::fs::write(&path, script).expect("a program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("executable");
    path.display().to_string()
}

#[allow(
    clippy::disallowed_methods,
    reason = "a test reads what its stand-in wrote"
)]
fn read(dir: &TestDir, name: &str) -> String {
    std::fs::read_to_string(dir.path().join(name)).unwrap_or_default()
}

const SAID: &str = r#"{"type":"system","subtype":"init"}
{"type":"result","subtype":"success","is_error":false,"result":"Checking the tests"}"#;

#[test]
fn the_program_is_started_once_without_tools_and_is_given_the_request_on_its_standard_input_and_the_login_by_name(
) {
    let dir = TestDir::new("claude-model-args");
    let program = stand_in(&dir, SAID);
    let model = ClaudeModel::new(
        fs(),
        env(
            &dir,
            &[
                ("PATH", "/usr/bin:/bin"),
                ("HOME", "/home/the-person"),
                ("CLAUDE_CODE_OAUTH_TOKEN", "test-token-1"),
                ("SECRET_OF_THE_PERSON", "test-not-for-the-question"),
            ],
        ),
    )
    .with(&program, Duration::from_secs(20));
    let answer = model.ask("haiku", "give a title for: check the tests");
    assert_eq!(answer, Ok("Checking the tests".to_owned()));
    let args = read(&dir, "args");
    assert!(args.contains("--tools\n\n"), "no tool: {args}");
    assert!(args.contains("--strict-mcp-config"), "{args}");
    assert!(args.contains("--no-session-persistence"), "{args}");
    assert!(
        !args.contains("check the tests"),
        "the request is never an argument: {args}"
    );
    assert_eq!(read(&dir, "stdin"), "give a title for: check the tests");
    assert_eq!(read(&dir, "login"), "test-token-1");
    let home = read(&dir, "home");
    assert_ne!(home, "/home/the-person", "a home of its own");
    assert!(
        !read(&dir, "names")
            .lines()
            .any(|n| n == "SECRET_OF_THE_PERSON"),
        "nothing of the environment but the login"
    );
    assert!(
        !std::path::Path::new(&read(&dir, "cwd").trim().to_owned()).exists(),
        "its folders are gone once it has answered"
    );
}

#[test]
fn without_a_login_nothing_is_started() {
    let dir = TestDir::new("claude-model-nologin");
    let program = stand_in(&dir, SAID);
    let model = ClaudeModel::new(fs(), env(&dir, &[("PATH", "/usr/bin:/bin")]))
        .with(&program, Duration::from_secs(20));
    assert_eq!(model.ask("haiku", "x"), Err(ModelFailure::NoLogin));
    assert_eq!(read(&dir, "args"), "", "the program never ran");
}

#[test]
fn a_program_that_does_not_answer_in_time_is_ended_and_fails() {
    let dir = TestDir::new("claude-model-slow");
    let path = dir.path().join("claude");
    #[allow(clippy::disallowed_methods, reason = "a test writes a program")]
    {
        std::fs::write(&path, "#!/bin/sh\nsleep 30\n").expect("a program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("x");
    }
    let model = ClaudeModel::new(
        fs(),
        env(
            &dir,
            &[
                ("PATH", "/usr/bin:/bin"),
                ("CLAUDE_CODE_OAUTH_TOKEN", "test-token-1"),
            ],
        ),
    )
    .with(&path.display().to_string(), Duration::from_millis(300));
    let answer = model.ask("haiku", "x");
    assert!(
        matches!(&answer, Err(ModelFailure::Failed { why }) if why.contains("in time")),
        "{answer:?}"
    );
}

#[test]
fn the_answer_is_the_result_and_nothing_else_of_the_stream() {
    assert_eq!(answer_of(SAID), Ok("Checking the tests".to_owned()));
    assert!(matches!(
        answer_of(r#"{"type":"result","is_error":false,"result":"  "}"#),
        Err(ModelFailure::Failed { .. })
    ));
    assert!(matches!(
        answer_of("not json at all"),
        Err(ModelFailure::Failed { .. })
    ));
}

#[test]
fn a_usage_limit_says_when_it_lifts_when_the_program_says_so() {
    let said = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1700000000}}
{"type":"result","is_error":true,"api_error_status":429,"result":"limit"}"#;
    assert_eq!(
        answer_of(said),
        Err(ModelFailure::UsageLimit {
            lifts_at: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        })
    );
    let unknown = r#"{"type":"result","is_error":true,"api_error_status":429,"result":"limit"}"#;
    assert_eq!(
        answer_of(unknown),
        Err(ModelFailure::UsageLimit { lifts_at: None })
    );
}

#[test]
fn a_refused_login_is_no_login_and_any_other_error_is_a_failure_that_holds_no_text_of_the_program()
{
    let refused = r#"{"type":"result","is_error":true,"api_error_status":401,"result":"bad"}"#;
    assert_eq!(answer_of(refused), Err(ModelFailure::NoLogin));
    let other = r#"{"type":"result","is_error":true,"result":"secret-looking-text"}"#;
    let Err(ModelFailure::Failed { why }) = answer_of(other) else {
        panic!()
    };
    assert!(!why.contains("secret-looking-text"));
}
