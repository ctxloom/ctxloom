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
    put(&tree.join("config.yaml"), "schema_version: 11\n");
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

/// Says, when the history is kept, whether somebody holds the tree's write lock: the commit is made under it, so that two changes at the
/// same time do not race for the branch.
struct LockSeen {
    inner: Git,
    held: std::sync::atomic::AtomicBool,
}

impl Versioned for LockSeen {
    fn made(
        &self,
        tree: &Path,
        created: bool,
        files: &[Touch],
        message: &str,
    ) -> Result<(), String> {
        let fs: Arc<dyn Fs> = Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap());
        let lock = tree.join("state/locks/write.lock");
        let taken = file_lock::lock_within(&*fs, &lock, std::time::Duration::from_millis(30));
        self.held
            .store(taken.is_err(), std::sync::atomic::Ordering::SeqCst);
        drop(taken);
        self.inner.made(tree, created, files, message)
    }
}

#[test]
fn test_the_commit_of_a_change_is_made_under_the_trees_write_lock() {
    let rig = rig("change-history-lock");
    mine(&rig, "first");
    let seen = LockSeen {
        inner: history(),
        held: std::sync::atomic::AtomicBool::new(false),
    };

    rig.with_history(|t| t.to_string(), (&Quiet, &Nobody), &seen)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "second",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    home: true,
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .unwrap();

    assert!(
        seen.held.load(std::sync::atomic::Ordering::SeqCst),
        "the commit was made after the write lock was let go"
    );
}

/// The program is killed when `moment` is reached.
struct DiesAt(crate::change::apply::Moment);

impl crate::change::apply::Moments for DiesAt {
    fn at(&self, moment: crate::change::apply::Moment) {
        assert!(moment != self.0, "killed at {moment:?}");
    }
}

#[test]
fn test_a_change_cut_off_before_its_commit_is_committed_at_the_next_use() {
    let rig = rig("change-history-cut-off");
    let tree = config_files::home_library(rig.dir.path());
    mine(&rig, "first");
    let history = history();
    let dies = DiesAt(crate::change::apply::Moment::Stepped);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.with_history(|t| t.to_string(), (&dies, &Nobody), &history)
            .change(|library, flags| {
                library.agent_write(
                    flags,
                    "second",
                    &AgentRequest {
                        engine: Some("claude-code".into()),
                        home: true,
                        ..AgentRequest::default()
                    },
                    false,
                )
            })
    }));
    assert!(killed.is_err());
    assert_eq!(commits(&tree), 1, "nothing was committed before the kill");

    // The next use of the library, whatever it changes elsewhere, settles what was cut off: its commit is made.
    let _ = rig
        .with_history(|t| t.to_string(), (&Quiet, &Nobody), &history)
        .settle(&rig.app);

    assert_eq!(commits(&tree), 2);
    assert!(git(&tree, &["show", "HEAD:config.yaml"]).contains("second"));
}

fn change_home_config(rig: &Rig) -> Result<(), crate::change::error::ChangeError> {
    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "mine",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    home: true,
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .map(drop)
}

/// A `config.yaml` that is a link (a folder of dotfiles): the change is written through to the file it names where that lies in the
/// person's own folders, and the link stays a link.
#[test]
fn test_a_config_that_is_a_link_into_the_persons_own_folders_is_written_through() {
    let rig = rig("change-link-through");
    let tree = config_files::home_library(rig.dir.path());
    let dotfiles = rig.dir.path().join("user/dotfiles/config.yaml");
    put(&dotfiles, "schema_version: 11\n");
    std::fs::create_dir_all(&tree).unwrap();
    std::os::unix::fs::symlink(&dotfiles, tree.join("config.yaml")).unwrap();

    change_home_config(&rig).unwrap();

    assert!(
        std::fs::symlink_metadata(tree.join("config.yaml"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link was replaced by a plain file"
    );
    assert!(std::fs::read_to_string(&dotfiles).unwrap().contains("mine"));
}

/// A link to a file outside the person's own folders is refused, and nothing is written.
#[test]
fn test_a_config_that_is_a_link_to_somewhere_else_is_refused_and_nothing_is_written() {
    let rig = rig("change-link-refused");
    let tree = config_files::home_library(rig.dir.path());
    let elsewhere = rig.dir.path().join("elsewhere/config.yaml");
    put(&elsewhere, "schema_version: 11\n");
    std::fs::create_dir_all(&tree).unwrap();
    std::os::unix::fs::symlink(&elsewhere, tree.join("config.yaml")).unwrap();

    let refused = change_home_config(&rig);

    assert!(refused.is_err());
    assert!(std::fs::symlink_metadata(tree.join("config.yaml"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_to_string(&elsewhere).unwrap(),
        "schema_version: 11\n"
    );
}

/// A project's `config.yaml` that is a link (it came with a clone) is not written through, wherever it leads.
#[test]
fn test_a_projects_config_that_is_a_link_is_refused_even_into_the_persons_folders() {
    let rig = rig("change-link-project");
    let own = rig.dir.path().join("user/dotfiles/config.yaml");
    put(&own, "schema_version: 10\n");
    let config = rig.app.join("config.yaml");
    std::fs::remove_file(&config).unwrap();
    std::os::unix::fs::symlink(&own, &config).unwrap();

    let refused = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.agent_remove(flags, "checker", true));

    assert!(refused.is_err());
    assert_eq!(
        std::fs::read_to_string(&own).unwrap(),
        "schema_version: 10\n"
    );
}
