//! Acceptance: a hook that finds its test's home gone leaves it gone.
//!
//! A stub engine's hook that fires after its test removed the temporary home
//! starts a daemon (`spawn_daemon` makes the home it runs in) and writes
//! beside the project, so the test's home comes back with a daemon in it. The
//! test's lifeline says which it is: one whose holder is gone means the test
//! ended, and nothing is started or made for it; one still held is a test
//! running, and a fresh home is made as a fresh install's is.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::tests::files;

const SESSION: &str = "projects/amber-quiet-heron/sessions/brisk-copper-moth";
const PROMPT: &str =
    include_str!("../../../../adapters/driven/engine-claude/src/fixtures/user_prompt_submit.json");

/// A hook run from a project directory that exists, over a home that does
/// not, its lifeline `lifeline`.
fn hook_over_a_missing_home(root: &Path, lifeline: &Path) -> crate::tests::Ran {
    let (home, project) = (root.join("home"), root.join("project"));
    files::mkdirs(&project);
    // What the engine did is its session's first run's, as its environment names it.
    let run = runs::run_text(
        &sessions::SessionName::parse(SESSION)
            .expect("a session name")
            .uid(),
        1,
    );
    let mut command = Command::new(crate::tests::binary());
    command
        .args(["hook", "claude-code", "execute", "UserPromptSubmit"])
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", crate::tests::temp_root())
        .env(crate::tests::LIFELINE, lifeline)
        .env(crate::tests::DAEMON_WAIT.0, crate::tests::DAEMON_WAIT.1)
        .env("CTXLOOM_ROOT", &project)
        .env("CTXLOOM_SESSION", SESSION)
        .env("CTXLOOM_RUN", run)
        .env("CTXLOOM_INCARNATION", "1")
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["PATH", "SystemRoot"] {
        if let Some(value) = crate::tests::host_var(name) {
            command.env(name, value);
        }
    }
    let mut child = command.spawn().expect("ctxloom runs");
    crate::tests::feed(child.stdin.take().expect("stdin"), PROMPT);
    crate::tests::Ran::of(child.wait_with_output().expect("the hook finishes"))
}

/// A hook run under the lifeline of a test that has ended is refused, and recreates neither the test's home nor its project state.
#[test]
fn test_a_hook_of_an_ended_test_makes_neither_its_home_nor_a_daemon() {
    let root = files::root();
    // A lifeline whose file is gone: its test has ended.
    let ended = root.root().join("lifeline-of-an-ended-test.lock");
    let ran = hook_over_a_missing_home(root.root(), &ended);
    assert_eq!(
        ran.envelope()["code"],
        "ctxloom-compose-test-ended",
        "{}",
        ran.said()
    );
    assert!(
        !files::exists(root.root().join("home")),
        "the ended test's home was made again: {}",
        ran.said()
    );
    assert!(
        !files::exists(root.root().join("project/.ctxloom")),
        "the ended test's project was written: {}",
        ran.said()
    );
}

/// A hook run under a live test's lifeline over a missing home succeeds and makes a fresh home.
#[test]
fn test_a_hook_of_a_running_test_makes_its_home() {
    let root = files::root();
    let ran = hook_over_a_missing_home(root.root(), crate::tests::lifeline());
    let made = files::exists(root.root().join("home"));
    // The daemon it started is the test's: ended here, and by its lifeline
    // were this to fail first.
    let _ = Command::new(crate::tests::binary())
        .args(["daemon", "stop"])
        .env_clear()
        .env("HOME", root.root().join("home"))
        .env("USERPROFILE", root.root().join("home"))
        .env("TMPDIR", crate::tests::temp_root())
        .env(crate::tests::LIFELINE, crate::tests::lifeline())
        .current_dir(root.root().join("project"))
        .output();
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert!(made, "a fresh home is made: {}", ran.said());
}
