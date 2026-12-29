//! ctxloom commits in the home library that it made itself, and nowhere else.
#![allow(
    clippy::disallowed_methods,
    reason = "the test looks at the repositories with git itself"
)]

use std::path::Path;
use std::process::Command;

use library_application::write::requests::AgentRequest;
use library_application::ItemKind;

use super::*;
use crate::change::apply::Quiet;
use crate::change::tell::Nobody;
use crate::change::work::tests::{put, rig, Rig};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=alice",
            "-c",
            "user.email=alice@example.com",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commits(dir: &Path) -> usize {
    git(dir, &["rev-list", "--count", "HEAD"]).parse().unwrap()
}

fn history() -> Git {
    let fs: Arc<dyn Fs> = Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap());
    Git::new(fs, Arc::new(process_env::EnvSnapshot::from_process()))
}

fn mine(rig: &Rig, name: &str) {
    let history = history();
    rig.with_history(|t| t.to_string(), (&Quiet, &Nobody), &history)
        .change(|library, flags| {
            library.agent_write(
                flags,
                name,
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    home: true,
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .unwrap();
}

#[test]
fn test_a_home_library_that_ctxloom_made_is_committed_to_once_for_each_change_by_ctxloom() {
    let rig = rig("change-history-home");
    let tree = config_files::home_library(rig.dir.path());

    mine(&rig, "first");
    assert_eq!(commits(&tree), 1);
    assert_eq!(git(&tree, &["log", "-1", "--format=%an"]), "ctxloom");

    mine(&rig, "second");

    assert_eq!(commits(&tree), 2);
    assert_eq!(git(&tree, &["log", "-1", "--format=%an"]), "ctxloom");
    assert!(git(&tree, &["show", "HEAD:config.yaml"]).contains("second"));
    assert_eq!(git(&tree, &["status", "--porcelain"]), "");
}

#[test]
fn test_a_home_library_in_a_repository_of_alice_s_own_is_not_committed_to() {
    let rig = rig("change-history-theirs");
    let tree = config_files::home_library(rig.dir.path());
    put(&tree.join("config.yaml"), "schema_version: 10\n");
    git(&tree, &["init", "--quiet", "--initial-branch=main"]);
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "--quiet", "-m", "alice's"]);

    mine(&rig, "first");

    assert_eq!(commits(&tree), 1);
    assert!(git(&tree, &["status", "--porcelain"]).contains("config.yaml"));
}

#[test]
fn test_the_library_of_a_project_under_version_control_is_not_committed_to() {
    let rig = rig("change-history-project");
    git(&rig.project, &["init", "--quiet", "--initial-branch=main"]);
    git(&rig.project, &["add", "-A"]);
    git(&rig.project, &["commit", "--quiet", "-m", "alice's"]);
    let history = history();

    rig.with_history(|t| t.to_string(), (&Quiet, &Nobody), &history)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    assert_eq!(commits(&rig.project), 1);
    assert!(git(&rig.project, &["status", "--porcelain"]).contains("tone.md"));
}
