//! The history of the home library: made by ctxloom, only there, and without running anything of the repository's.
#![allow(
    clippy::disallowed_methods,
    reason = "the test looks at the repository with git itself, and writes the programs that must not run"
)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use file_system::{Fs, Perms};
use process_env::EnvSnapshot;
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn vcs() -> LibraryVcs {
    LibraryVcs::new(fs(), Arc::new(EnvSnapshot::from_process()))
}

fn put(path: &Path, text: &str) {
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

/// Git as a person would run it in `dir`, with an identity of its own.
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

fn kept(path: &str, there: bool) -> Kept {
    Kept {
        path: path.to_string(),
        there,
    }
}

/// A home library that ctxloom made: one file, and its own repository.
fn home(name: &str) -> (TestDir, PathBuf) {
    let dir = TestDir::new(name);
    let tree = dir.path().join("library");
    put(&tree.join("config.yaml"), "schema_version: 10\n");
    put(&tree.join("state/locks/write.lock"), "");
    assert!(vcs().create_owned(&tree).unwrap());
    (dir, tree)
}

#[test]
fn test_a_home_library_that_ctxloom_made_has_its_own_repository_with_one_commit_by_ctxloom() {
    let (_dir, tree) = home("library-vcs-create");

    assert!(vcs().owned(&tree));
    assert_eq!(commits(&tree), 1);
    assert_eq!(git(&tree, &["log", "-1", "--format=%an"]), "ctxloom");
    assert_eq!(git(&tree, &["ls-files"]), ".gitignore\nconfig.yaml");
    assert_eq!(git(&tree, &["status", "--porcelain"]), "");
}

#[test]
fn test_a_change_is_one_new_commit_by_ctxloom_of_the_bytes_that_were_written() {
    let (_dir, tree) = home("library-vcs-change");
    put(
        &tree.join("content/bundles/v2/house/fragments/rules.md"),
        "RULES\n",
    );

    let made = vcs()
        .commit(
            &tree,
            &[kept("content/bundles/v2/house/fragments/rules.md", true)],
            "ctxloom: fragment create",
        )
        .unwrap();

    assert!(made.is_some());
    assert_eq!(commits(&tree), 2);
    assert_eq!(
        git(&tree, &["log", "-1", "--format=%an|%s"]),
        "ctxloom|ctxloom: fragment create"
    );
    assert_eq!(
        git(
            &tree,
            &["show", "HEAD:content/bundles/v2/house/fragments/rules.md"]
        ),
        "RULES"
    );
    assert_eq!(git(&tree, &["status", "--porcelain"]), "");
}

#[test]
fn test_a_file_that_is_gone_is_gone_from_the_commit_and_a_change_of_nothing_is_no_commit() {
    let (_dir, tree) = home("library-vcs-gone");
    put(&tree.join("a.md"), "A\n");
    vcs().commit(&tree, &[kept("a.md", true)], "add").unwrap();
    fs().remove_file(&tree.join("a.md")).unwrap();

    let gone = vcs()
        .commit(&tree, &[kept("a.md", false)], "remove")
        .unwrap();
    let nothing = vcs()
        .commit(&tree, &[kept("a.md", false)], "again")
        .unwrap();

    assert!(gone.is_some() && nothing.is_none());
    assert_eq!(commits(&tree), 3);
    assert_eq!(git(&tree, &["ls-files"]), ".gitignore\nconfig.yaml");
}

/// What she staged in the library stays staged when ctxloom commits something else: the commit changes the entries it is about.
#[test]
fn test_what_the_person_staged_stays_staged_when_a_change_of_ctxloom_is_committed() {
    let (_dir, tree) = home("library-vcs-staged");
    put(&tree.join("notes.md"), "NOTES\n");
    git(&tree, &["add", "notes.md"]);
    put(&tree.join("a.md"), "A\n");

    vcs().commit(&tree, &[kept("a.md", true)], "add").unwrap();

    assert_eq!(
        git(&tree, &["status", "--porcelain"]),
        "A  notes.md",
        "what she staged was unstaged by the commit"
    );
    assert_eq!(
        git(&tree, &["ls-tree", "-r", "--name-only", "HEAD"]),
        ".gitignore\na.md\nconfig.yaml"
    );
}

/// A file that she changed after ctxloom wrote it, and has not staged, is not swept into the index or the commit.
#[test]
fn test_what_the_person_changed_and_did_not_stage_stays_unstaged() {
    let (_dir, tree) = home("library-vcs-unstaged");
    put(&tree.join("config.yaml"), "schema_version: 10\n# hers\n");
    put(&tree.join("a.md"), "A\n");

    vcs().commit(&tree, &[kept("a.md", true)], "add").unwrap();

    assert_eq!(git(&tree, &["status", "--porcelain"]), "M config.yaml");
}

#[test]
fn test_a_library_in_a_repository_of_somebody_else_s_is_never_committed_to() {
    let dir = TestDir::new("library-vcs-theirs");
    let tree = dir.path().join("library");
    put(&tree.join("config.yaml"), "schema_version: 10\n");
    git(&tree, &["init", "--quiet", "--initial-branch=main"]);
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "--quiet", "-m", "alice's"]);
    put(&tree.join("a.md"), "A\n");

    let made = vcs()
        .commit(&tree, &[kept("a.md", true)], "ctxloom")
        .unwrap();

    assert!(!vcs().owned(&tree));
    assert_eq!(made, None);
    assert_eq!(commits(&tree), 1);
    assert!(
        !vcs().create_owned(&tree).unwrap(),
        "it has a repository already"
    );
}

#[test]
fn test_a_library_inside_a_repository_that_is_not_its_own_root_is_never_committed_to() {
    let dir = TestDir::new("library-vcs-around");
    let outer = dir.path().join("dotfiles");
    put(&outer.join("README"), "mine\n");
    git(&outer, &["init", "--quiet", "--initial-branch=main"]);
    git(&outer, &["add", "-A"]);
    git(&outer, &["commit", "--quiet", "-m", "mine"]);
    let tree = outer.join(".ctxloom");
    put(&tree.join("config.yaml"), "schema_version: 10\n");

    let made = vcs()
        .commit(&tree, &[kept("config.yaml", true)], "ctxloom")
        .unwrap();

    assert_eq!(made, None);
    assert_eq!(commits(&outer), 1);
}

#[test]
fn test_a_mark_in_a_repository_that_is_not_the_folder_s_own_does_not_make_it_ctxloom_s() {
    let dir = TestDir::new("library-vcs-mark-around");
    let outer = dir.path().join("outer");
    put(&outer.join("README"), "mine\n");
    git(&outer, &["init", "--quiet", "--initial-branch=main"]);
    git(&outer, &["config", "--local", "ctxloom.owned", "true"]);
    git(&outer, &["add", "-A"]);
    git(&outer, &["commit", "--quiet", "-m", "mine"]);
    let tree = outer.join("library");
    put(&tree.join("config.yaml"), "x\n");

    assert!(!vcs().owned(&tree));
}

#[test]
fn test_no_hook_no_filter_and_no_watcher_of_the_repository_is_run() {
    let (dir, tree) = home("library-vcs-nothing-runs");
    let spy = dir.path().join("spy.sh");
    let log = dir.path().join("ran");
    put(
        &spy,
        &format!("#!/bin/sh\necho \"$0 $*\" >> {}\ncat\n", log.display()),
    );
    std::fs::set_permissions(&spy, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    for hook in [
        "pre-commit",
        "post-commit",
        "reference-transaction",
        "post-checkout",
        "pre-auto-gc",
    ] {
        let path = tree.join(".git/hooks").join(hook);
        put(
            &path,
            &format!("#!/bin/sh\necho {hook} >> {}\n", log.display()),
        );
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
    git(
        &tree,
        &[
            "config",
            "--local",
            "filter.spy.clean",
            spy.to_str().unwrap(),
        ],
    );
    git(
        &tree,
        &[
            "config",
            "--local",
            "filter.spy.smudge",
            spy.to_str().unwrap(),
        ],
    );
    git(
        &tree,
        &["config", "--local", "core.fsmonitor", spy.to_str().unwrap()],
    );
    put(&tree.join(".gitattributes"), "* filter=spy\n");
    put(&tree.join("a.md"), "FILTER-ME\n");

    let made = vcs()
        .commit(
            &tree,
            &[kept("a.md", true), kept(".gitattributes", true)],
            "ctxloom: change",
        )
        .unwrap();

    assert!(made.is_some());
    assert!(
        !fs().exists(&log).unwrap(),
        "something of the repository ran: {:?}",
        std::fs::read_to_string(&log)
    );
    assert_eq!(git(&tree, &["show", "HEAD:a.md"]), "FILTER-ME");

    // The control: plain git in the same repository runs the hook, the watcher and the filter, so the empty log above says something.
    put(&tree.join("a.md"), "FILTER-ME-AGAIN\n");
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "--quiet", "-m", "control"]);
    let ran = std::fs::read_to_string(&log).unwrap_or_default();
    for mark in ["post-commit", "reference-transaction"] {
        assert!(ran.contains(mark), "plain git did not run {mark}: {ran:?}");
    }
    assert!(
        ran.contains("spy.sh"),
        "plain git did not run the filter: {ran:?}"
    );
}
