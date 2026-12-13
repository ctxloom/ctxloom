//! The library's version control over real git in temporary directories:
//! a revision records only the paths of its one step, inside the tree's lock,
//! and only in a repository ctxloom owns.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ctxloom_ports::{Commit, Integrated, LibraryVcs, Revision};

use crate::fixtures::{env, exists, fs, mkdirs, put, root, slurp};
use crate::{Git, GitLibraryVcs};

const FILE: &str = "content/bundles/v2/demo/fragments/a.md";
const OTHER: &str = "content/bundles/v2/demo/fragments/b.md";

/// git with a clean identity and none of the caller's environment.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", env().var("PATH").unwrap_or_default())
        .env("HOME", dir)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn vcs() -> GitLibraryVcs {
    GitLibraryVcs::new(fs(), Git::on(fs(), env()))
}

/// A repository whose root is the tree, holding `FILE` committed, that ctxloom made: it carries
/// ctxloom's ownership mark.
fn library(root: &Path) -> PathBuf {
    let tree = human_library(root);
    vcs().own(&dir(&tree)).unwrap();
    tree
}

/// The same repository as a human makes it: no mark.
fn human_library(root: &Path) -> PathBuf {
    let tree = root.join("library");
    mkdirs(tree.join("content/bundles/v2/demo/fragments"));
    git(&tree, &["init", "-q"]);
    put(tree.join(FILE), "one\n");
    put(tree.join(".gitignore"), "state/\n");
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "-q", "-m", "first"]);
    tree
}

fn change(request: &str, paths: &[&str]) -> Commit {
    Commit {
        request_id: request.to_string(),
        run: Some("run-1".to_string()),
        subject: "fragment edit".to_string(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
    }
}

fn dir(tree: &Path) -> String {
    tree.display().to_string()
}

/// A revision records only the paths of its step, with the request and the run as trailers,
/// and leaves what else changed (or was staged) as it was.
#[test]
fn test_a_commit_records_only_the_steps_paths_with_its_trailers() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    put(tree.join(OTHER), "by hand\n");
    git(&tree, &["add", OTHER]);
    let revision = vcs()
        .commit(&dir(&tree), &change("req-1", &[FILE]))
        .unwrap()
        .expect("a revision");
    assert_eq!(revision.as_str(), git(&tree, &["rev-parse", "HEAD"]).trim());
    assert_eq!(
        git(&tree, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        FILE
    );
    let message = git(&tree, &["log", "-1", "--format=%B"]);
    assert!(message.starts_with("fragment edit\n"), "{message}");
    assert!(message.contains("Ctxloom-Request: req-1"), "{message}");
    assert!(message.contains("Ctxloom-Run: run-1"), "{message}");
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("A  {OTHER}"),
        "what was staged beside it stays staged and unrecorded"
    );
}

/// A removed or moved path is recorded as gone.
#[test]
fn test_a_removed_path_is_recorded_by_a_commit() {
    let root = root();
    let tree = library(root.root());
    fs().remove_file(&tree.join(FILE)).unwrap();
    let revision = vcs()
        .commit(&dir(&tree), &change("req-2", &[FILE]))
        .unwrap();
    assert!(revision.is_some());
    assert!(!exists(tree.join(FILE)));
    assert_eq!(git(&tree, &["ls-files"]).trim(), ".gitignore");
}

/// Paths that hold what the last revision held record nothing.
#[test]
fn test_a_commit_of_what_the_last_revision_held_records_nothing() {
    let root = root();
    let tree = library(root.root());
    let before = git(&tree, &["rev-parse", "HEAD"]);
    assert_eq!(
        vcs()
            .commit(&dir(&tree), &change("req-3", &[FILE]))
            .unwrap(),
        None
    );
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]), before);
}

/// A repository the human made at the tree's root is theirs: without ctxloom's ownership mark it
/// is not opened, listed or committed to, whatever it holds, and its history is as it was.
#[test]
fn test_a_repository_the_human_made_at_the_tree_root_is_never_committed_to() {
    let root = root();
    let tree = human_library(root.root());
    put(tree.join(FILE), "two\n");
    let before = git(&tree, &["rev-parse", "HEAD"]);
    assert_eq!(vcs().open(&dir(&tree), None).unwrap(), None);
    assert_eq!(
        vcs()
            .commit(&dir(&tree), &change("req-0", &[FILE]))
            .unwrap(),
        None
    );
    assert_eq!(vcs().list(&dir(&tree), None).unwrap(), vec![]);
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("M {FILE}")
    );
}

/// ctxloom's mark makes a repository its own: it is opened and committed to, and the mark lives in
/// the repository's own git config, nowhere tracked.
#[test]
fn test_a_repository_ctxloom_marked_is_owned_and_the_mark_is_in_its_git_config() {
    let root = root();
    let tree = library(root.root());
    assert!(vcs().open(&dir(&tree), None).unwrap().is_some());
    assert_eq!(
        git(&tree, &["config", "--local", "--get", "ctxloom.owned"]).trim(),
        "true"
    );
    assert_eq!(
        git(&tree, &["ls-files"]).lines().collect::<Vec<_>>(),
        [".gitignore", FILE],
        "no tracked mark"
    );
}

/// No hook of any kind runs inside a commit ctxloom makes: not the repository's `post-commit` (which
/// `--no-verify` does not stop), nor a global one.
#[test]
fn test_no_hook_runs_for_a_commit() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    let marker = root.root().join("hook-ran");
    let hook = tree.join(".git/hooks/post-commit");
    mkdirs(hook.parent().unwrap());
    crate::fixtures::put(&hook, &format!("#!/bin/sh\ntouch {}\n", marker.display()));
    git(&tree, &["config", "core.hooksPath", ".git/hooks"]);
    std::process::Command::new("chmod")
        .args(["+x", &hook.display().to_string()])
        .status()
        .unwrap();
    put(tree.join(FILE), "two\n");
    assert!(vcs()
        .commit(&dir(&tree), &change("req-hook", &[FILE]))
        .unwrap()
        .is_some());
    assert!(!exists(&marker), "the hook ran");
}

/// No directory below the tree is trusted for hooks: one planted at the place an earlier build kept
/// its empty hooks directory is never read.
#[test]
fn test_a_hook_planted_in_the_trees_state_is_never_run() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    let marker = root.root().join("planted-ran");
    let hooks = tree.join("state/no-hooks");
    mkdirs(&hooks);
    let hook = hooks.join("post-commit");
    crate::fixtures::put(&hook, &format!("#!/bin/sh\ntouch {}\n", marker.display()));
    std::process::Command::new("chmod")
        .args(["+x", &hook.display().to_string()])
        .status()
        .unwrap();
    put(tree.join(FILE), "two\n");
    assert!(vcs()
        .commit(&dir(&tree), &change("req-planted", &[FILE]))
        .unwrap()
        .is_some());
    assert!(!exists(&marker), "a planted hook ran");
}

/// A tree with no `.git` is decided owned or not without running git at all.
#[test]
fn test_a_tree_with_no_git_directory_costs_no_git() {
    let root = root();
    let tree = root.root().join("home");
    mkdirs(&tree);
    let never = Git::new(
        fs(),
        "/nonexistent/git-that-must-not-run",
        std::time::Duration::from_secs(1),
        env(),
    );
    let vcs = GitLibraryVcs::new(fs(), never);
    assert_eq!(vcs.open(&dir(&tree), None).unwrap(), None);
    assert_eq!(
        vcs.commit(&dir(&tree), &change("req-0", &[FILE])).unwrap(),
        None
    );
}

/// A tree inside the human's own repository is theirs: ctxloom adds no commit to it.
#[test]
fn test_a_tree_inside_the_humans_repository_is_never_committed_to() {
    let root = root();
    let project = root.root().join("project");
    mkdirs(project.join(".ctxloom/content/bundles/v2/demo/fragments"));
    git(&project, &["init", "-q"]);
    put(project.join("README"), "x\n");
    git(&project, &["add", "-A"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let tree = project.join(".ctxloom");
    put(tree.join(FILE), "edit\n");
    let before = git(&project, &["rev-parse", "HEAD"]);
    assert_eq!(vcs().open(&dir(&tree), None).unwrap(), None);
    assert_eq!(
        vcs()
            .commit(&dir(&tree), &change("req-4", &[FILE]))
            .unwrap(),
        None
    );
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
}

/// A directory that is no repository is no tree ctxloom commits to, and says so without failing.
#[test]
fn test_a_directory_that_is_no_repository_is_never_committed_to() {
    let root = root();
    let tree = root.root().join("home");
    mkdirs(tree.join("content/bundles/v2/demo/fragments"));
    put(tree.join(FILE), "x\n");
    assert_eq!(vcs().open(&dir(&tree), None).unwrap(), None);
    assert_eq!(
        vcs()
            .commit(&dir(&tree), &change("req-5", &[FILE]))
            .unwrap(),
        None
    );
    assert_eq!(vcs().list(&dir(&tree), None).unwrap(), vec![]);
    vcs().release(&dir(&tree)).unwrap();
}

/// A commit is made inside the tree's lock: while another step holds it the commit waits its
/// time and then refuses, and once the lock is let go the commit is made.
#[test]
fn test_a_commit_takes_the_trees_lock() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    let lock = tree.join("state/locks/tree.lock");
    mkdirs(lock.parent().unwrap());
    let held = file_lock::lock_within(&*fs(), &lock, Duration::from_secs(5)).unwrap();
    let refused = vcs()
        .lock_waiting(Duration::from_millis(100))
        .commit(&dir(&tree), &change("req-6", &[FILE]))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-tree-locked");
    drop(held);
    assert!(vcs()
        .commit(&dir(&tree), &change("req-6", &[FILE]))
        .unwrap()
        .is_some());
}

/// A project's library is the `.ctxloom` of a repository that is the human's: a revision's file is
/// asked for by its path from the tree's own directory, not from the repository's root.
#[test]
fn test_show_asks_for_a_path_from_the_tree_not_the_repository_root() {
    let root = root();
    let repository = root.root().join("project");
    mkdirs(repository.join(".ctxloom/content/bundles/v2/demo/fragments"));
    git(&repository, &["init", "-q"]);
    put(repository.join("README.md"), "the human's\n");
    put(repository.join(".ctxloom").join(FILE), "one\n");
    git(&repository, &["add", "-A"]);
    git(&repository, &["commit", "-q", "-m", "first"]);
    let head = Revision::new(git(&repository, &["rev-parse", "HEAD"]).trim());
    let tree = repository.join(".ctxloom");
    assert_eq!(
        vcs().show(&dir(&tree), &head, FILE).unwrap(),
        Some(b"one\n".to_vec()),
        "the tree's file, from the tree's own directory"
    );
    assert_eq!(
        vcs().show(&dir(&tree), &head, "README.md").unwrap(),
        None,
        "a file of the repository outside the tree is not the tree's"
    );
    assert_eq!(
        vcs().show(&dir(&tree), &head, "../README.md").unwrap(),
        None,
        "a path that leaves the tree is not asked for"
    );
}

/// The library's files at a revision are listed with ctxloom's content ids (the SHA-256 of the
/// bytes), shown as the revision held them, and a diff names what differs and what it became.
#[test]
fn test_list_show_and_diff_speak_in_content_ids() {
    use sha2::Digest;
    let root = root();
    let tree = library(root.root());
    let first = Revision::new(git(&tree, &["rev-parse", "HEAD"]).trim());
    put(tree.join(FILE), "two\n");
    put(tree.join(OTHER), "new\n");
    put(tree.join("notes.txt"), "not the library\n");
    let second = vcs()
        .commit(&dir(&tree), &change("req-7", &[FILE, OTHER]))
        .unwrap()
        .unwrap();
    let id = |bytes: &[u8]| hex::encode(sha2::Sha256::digest(bytes));
    let listed = vcs().list(&dir(&tree), Some(&second)).unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|b| (b.path.as_str(), b.oid.clone()))
            .collect::<Vec<_>>(),
        vec![(FILE, id(b"two\n")), (OTHER, id(b"new\n"))]
    );
    assert_eq!(
        vcs().list(&dir(&tree), Some(&first)).unwrap().len(),
        1,
        "as the first revision held it"
    );
    assert_eq!(
        vcs().show(&dir(&tree), &first, FILE).unwrap(),
        Some(b"one\n".to_vec())
    );
    assert_eq!(vcs().show(&dir(&tree), &first, OTHER).unwrap(), None);
    let diff = vcs().diff(&dir(&tree), &first, &second).unwrap();
    assert_eq!(
        diff.iter()
            .map(|b| (b.path.as_str(), b.oid.clone()))
            .collect::<Vec<_>>(),
        vec![(FILE, id(b"two\n")), (OTHER, id(b"new\n"))]
    );
}

/// A checkout of the tree standing at a base revision is the tree's own: its head is that revision.
#[test]
fn test_open_names_the_revision_the_checkout_stands_at() {
    let root = root();
    let tree = library(root.root());
    let head = Revision::new(git(&tree, &["rev-parse", "HEAD"]).trim());
    let opened = vcs().open(&dir(&tree), None).unwrap().expect("owned");
    assert_eq!(opened.head, Some(head.clone()));
    assert_eq!(opened.dir, dir(&tree));
    vcs().release(&dir(&tree)).unwrap();
    assert!(exists(&tree), "released WIP-safe: nothing removed");
}

/// A run's checkout (a linked worktree) integrates by fast-forwarding the canonical branch, in
/// the primary checkout, to its revision.
#[test]
fn test_integrate_fast_forwards_the_canonical_branch() {
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(run.join(FILE), "from the run\n");
    let revision = vcs()
        .commit(&dir(&run), &change("req-8", &[FILE]))
        .unwrap()
        .unwrap();
    let integrated = vcs().integrate(&dir(&run), &revision).unwrap();
    assert_eq!(integrated, Integrated::Integrated(revision.clone()));
    assert_eq!(
        git(&primary, &["rev-parse", "main"]).trim(),
        revision.as_str()
    );
    assert_eq!(slurp(primary.join(FILE)), "from the run\n");
}

/// A canonical branch that moved on by changing the same path is a conflict, named by its
/// paths, and nothing is merged or moved.
#[test]
fn test_integrate_names_the_paths_both_sides_changed() {
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(run.join(FILE), "from the run\n");
    let revision = vcs()
        .commit(&dir(&run), &change("req-9", &[FILE]))
        .unwrap()
        .unwrap();
    put(primary.join(FILE), "by hand\n");
    git(&primary, &["commit", "-q", "-am", "by hand"]);
    let before = git(&primary, &["rev-parse", "main"]);
    assert_eq!(
        vcs().integrate(&dir(&run), &revision).unwrap(),
        Integrated::Conflict(vec![FILE.to_string()])
    );
    assert_eq!(git(&primary, &["rev-parse", "main"]), before);
}

/// A checkout moves forward to a descendant of where it stands, and not to one that is not.
#[test]
fn test_advance_moves_a_checkout_forward_only() {
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(primary.join(OTHER), "ahead\n");
    git(&primary, &["add", "-A"]);
    git(&primary, &["commit", "-q", "-m", "ahead"]);
    let ahead = Revision::new(git(&primary, &["rev-parse", "main"]).trim());
    assert_eq!(vcs().advance(&dir(&run), &ahead).unwrap(), ahead);
    assert_eq!(slurp(run.join(OTHER)), "ahead\n");
    put(run.join(FILE), "diverged\n");
    git(&run, &["commit", "-q", "-am", "diverged"]);
    git(&primary, &["commit", "-q", "--allow-empty", "-m", "more"]);
    let beyond = Revision::new(git(&primary, &["rev-parse", "main"]).trim());
    assert_eq!(
        vcs().advance(&dir(&run), &beyond).unwrap_err().code(),
        "worktree-git-library-vcs"
    );
}

/// Holds `tree`'s lock, for the length of the guard.
fn held_lock(tree: &Path) -> file_lock::Locked {
    let lock = tree.join("state/locks/tree.lock");
    mkdirs(lock.parent().unwrap());
    file_lock::lock_within(&*fs(), &lock, Duration::from_secs(5)).unwrap()
}

/// A primary checkout with a run's linked worktree beside it, the run's branch ahead of the primary by one revision.
fn run_ahead(root: &Path) -> (PathBuf, PathBuf, Revision) {
    let primary = library(root);
    let run = root.join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(run.join(FILE), "from the run\n");
    let revision = vcs()
        .commit(&dir(&run), &change("req-ahead", &[FILE]))
        .unwrap()
        .unwrap();
    (primary, run, revision)
}

/// Entering a checkout at a base revision moves its files, so it waits for the tree's lock as a commit does and refuses after its time, changing nothing.
#[test]
fn test_open_at_a_base_takes_the_trees_lock() {
    let root = root();
    let (_primary, run, _) = run_ahead(root.root());
    let base = Revision::new(git(&run, &["rev-parse", "HEAD~1"]).trim());
    let held = held_lock(&run);
    let refused = vcs()
        .lock_waiting(Duration::from_millis(100))
        .open(&dir(&run), Some(&base))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-tree-locked");
    drop(held);
    assert!(vcs().open(&dir(&run), Some(&base)).unwrap().is_some());
}

/// Advancing a checkout rewrites its files, so it takes the tree's lock first and, refused, moves nothing.
#[test]
fn test_advance_takes_the_trees_lock() {
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(primary.join(OTHER), "ahead\n");
    git(&primary, &["add", "-A"]);
    git(&primary, &["commit", "-q", "-m", "ahead"]);
    let ahead = Revision::new(git(&primary, &["rev-parse", "main"]).trim());
    let before = git(&run, &["rev-parse", "HEAD"]);
    let held = held_lock(&run);
    let refused = vcs()
        .lock_waiting(Duration::from_millis(100))
        .advance(&dir(&run), &ahead)
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-tree-locked");
    assert_eq!(git(&run, &["rev-parse", "HEAD"]), before);
    drop(held);
    assert_eq!(vcs().advance(&dir(&run), &ahead).unwrap(), ahead);
}

/// An integration rewrites the PRIMARY checkout's files, so it waits for the primary's lock too: a commit in the primary holds the index, and the integration must not meet git's own index.lock.
#[test]
fn test_integrate_takes_the_primarys_lock() {
    let root = root();
    let (primary, run, revision) = run_ahead(root.root());
    let before = git(&primary, &["rev-parse", "main"]);
    let held = held_lock(&primary);
    let refused = vcs()
        .lock_waiting(Duration::from_millis(100))
        .integrate(&dir(&run), &revision)
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-tree-locked");
    assert_eq!(git(&primary, &["rev-parse", "main"]), before);
    drop(held);
    assert_eq!(
        vcs().integrate(&dir(&run), &revision).unwrap(),
        Integrated::Integrated(revision)
    );
}

/// An integration also takes the lock of the run's own tree.
#[test]
fn test_integrate_takes_the_runs_own_lock() {
    let root = root();
    let (_primary, run, revision) = run_ahead(root.root());
    let held = held_lock(&run);
    let refused = vcs()
        .lock_waiting(Duration::from_millis(100))
        .integrate(&dir(&run), &revision)
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-tree-locked");
    drop(held);
}

/// A primary checkout ctxloom does not own is never fast-forwarded: the run's checkout is a worktree of a bare repository (no working files of ctxloom's), so the integration is unreachable and moves nothing.
#[test]
fn test_integrate_refuses_a_primary_ctxloom_does_not_own() {
    let root = root();
    let bare = root.root().join("mirror.git");
    mkdirs(&bare);
    git(&bare, &["init", "-q", "--bare"]);
    git(&bare, &["config", "--local", "ctxloom.owned", "true"]);
    let seed = library(root.root());
    git(&seed, &["push", "-q", &dir(&bare), "main"]);
    let run = root.root().join("run-checkout");
    git(
        &bare,
        &["worktree", "add", "-q", "-b", "run", &dir(&run), "main"],
    );
    put(run.join(FILE), "from the run\n");
    let revision = vcs()
        .commit(&dir(&run), &change("req-bare", &[FILE]))
        .unwrap()
        .unwrap();
    let before = git(&bare, &["rev-parse", "main"]);
    assert_eq!(
        vcs().integrate(&dir(&run), &revision).unwrap(),
        Integrated::Unreachable
    );
    assert_eq!(git(&bare, &["rev-parse", "main"]), before);
}

/// Installs hook `name` in `primary`'s repository (shared by its linked worktrees) that touches a marker, and returns the marker.
fn marking_hook(root: &Path, primary: &Path, name: &str) -> PathBuf {
    let marker = root.join(format!("{name}-ran"));
    let hooks = primary.join(".git/hooks");
    let hook = hooks.join(name);
    mkdirs(&hooks);
    crate::fixtures::put(&hook, &format!("#!/bin/sh\ntouch {}\n", marker.display()));
    git(
        primary,
        &["config", "core.hooksPath", &hooks.display().to_string()],
    );
    std::process::Command::new("chmod")
        .args(["+x", &hook.display().to_string()])
        .status()
        .unwrap();
    marker
}

/// An integration fast-forwards the primary with `git merge`, which runs `post-merge`: no hook runs inside ctxloom's write.
#[test]
fn test_no_hook_runs_for_an_integration() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let (primary, run, revision) = run_ahead(root.root());
    let marker = marking_hook(root.root(), &primary, "post-merge");
    assert_eq!(
        vcs().integrate(&dir(&run), &revision).unwrap(),
        Integrated::Integrated(revision)
    );
    assert!(!exists(&marker), "the post-merge hook ran");
}

/// Advancing a checkout is a `git merge` too: no hook runs for it.
#[test]
fn test_no_hook_runs_for_an_advance() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(primary.join(OTHER), "ahead\n");
    git(&primary, &["add", "-A"]);
    git(&primary, &["commit", "-q", "-m", "ahead"]);
    let ahead = Revision::new(git(&primary, &["rev-parse", "main"]).trim());
    let marker = marking_hook(root.root(), &primary, "post-merge");
    assert_eq!(vcs().advance(&dir(&run), &ahead).unwrap(), ahead);
    assert!(!exists(&marker), "the post-merge hook ran");
}

/// Entering a checkout at a base revision is a `git merge`: no hook runs for it.
#[test]
fn test_no_hook_runs_for_an_open_at_a_base() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let primary = library(root.root());
    let run = root.root().join("run-checkout");
    git(
        &primary,
        &["worktree", "add", "-q", "-b", "run", &dir(&run)],
    );
    put(primary.join(OTHER), "ahead\n");
    git(&primary, &["add", "-A"]);
    git(&primary, &["commit", "-q", "-m", "ahead"]);
    let base = Revision::new(git(&primary, &["rev-parse", "main"]).trim());
    let marker = marking_hook(root.root(), &primary, "post-merge");
    assert!(vcs().open(&dir(&run), Some(&base)).unwrap().is_some());
    assert_eq!(slurp(run.join(OTHER)), "ahead\n", "the merge happened");
    assert!(!exists(&marker), "the post-merge hook ran");
}

/// A checkout of a repository a human made (no ctxloom mark) is never advanced: the call is refused and nothing moves.
#[test]
fn test_advance_refuses_a_repository_ctxloom_does_not_own() {
    let root = root();
    let tree = human_library(root.root());
    put(tree.join(OTHER), "ahead\n");
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "-q", "-m", "ahead"]);
    let head = git(&tree, &["rev-parse", "HEAD"]);
    let behind = Revision::new(git(&tree, &["rev-parse", "HEAD~1"]).trim());
    git(&tree, &["reset", "-q", "--hard", behind.as_str()]);
    let ahead = Revision::new(head.trim());
    let refused = vcs().advance(&dir(&tree), &ahead).unwrap_err();
    assert_eq!(refused.code(), "worktree-git-library-vcs");
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]).trim(), behind.as_str());
}

// D-layout (S6): the home library is a repository ctxloom makes and marks as
// its own; no other is ever committed into.

/// A library directory with files and no repository: what a migrated home is.
fn bare_library(root: &Path) -> PathBuf {
    let tree = root.join("library");
    mkdirs(tree.join("content/bundles/v2/demo/fragments"));
    put(tree.join(FILE), "one\n");
    put(tree.join("config.yaml"), "schema_version: 8\n");
    mkdirs(tree.join("secrets"));
    put(
        tree.join("secrets/docs.yaml"),
        "headers:\n  Authorization: SECRET\n",
    );
    tree
}

/// Creating the owned repository makes one at the tree's root, marks it, ignores what is never the
/// library's (the state, the cache, the secrets), and records the files that are as its first
/// revision, with no secret in it.
#[test]
fn test_creating_the_owned_library_makes_a_marked_repository_without_the_secrets() {
    let root = root();
    let tree = bare_library(root.root());
    assert!(vcs().create_owned(&dir(&tree)).unwrap(), "it made one");
    assert_eq!(
        git(&tree, &["config", "--local", "--get", "ctxloom.owned"]).trim(),
        "true"
    );
    let ignored = slurp(tree.join(".gitignore"));
    for entry in ["state/", "cache/", "secrets/"] {
        assert!(ignored.lines().any(|line| line == entry), "{ignored}");
    }
    let tracked = git(&tree, &["ls-files"]);
    assert!(tracked.lines().any(|l| l == FILE), "{tracked}");
    assert!(tracked.lines().any(|l| l == "config.yaml"), "{tracked}");
    assert!(
        !tracked.contains("secrets"),
        "the overlay is untracked: {tracked}"
    );
    let log = git(&tree, &["log", "--format=%an|%s"]);
    assert_eq!(log.lines().count(), 1, "one first revision: {log}");
}

/// A repository that is already there, the human's or ctxloom's own, is left as it is.
#[test]
fn test_creating_the_owned_library_never_touches_a_repository_that_is_there() {
    let root = root();
    let tree = bare_library(root.root());
    git(&tree, &["init", "-q"]);
    assert!(!vcs().create_owned(&dir(&tree)).unwrap(), "it made none");
    assert!(
        !git(&tree, &["config", "--local", "--list"]).contains("ctxloom"),
        "no mark on a repository it did not make"
    );
    assert!(!exists(tree.join(".gitignore")), "nothing written into it");
}

/// A library the version control did not make whole is never made a repository by a commit: a tree
/// with no repository is no one's, so a write into it records nothing.
#[test]
fn test_a_commit_never_makes_a_repository_of_a_tree_that_has_none() {
    let root = root();
    let tree = bare_library(root.root());
    put(tree.join(FILE), "two\n");
    assert_eq!(
        vcs()
            .commit(&dir(&tree), &change("req-9", &[FILE]))
            .unwrap(),
        None
    );
    assert!(!exists(tree.join(".git")));
}

/// A fresh library appears whole by one rename: marked, its secrets ignored, its first revision
/// made, and no staging left beside it.
#[test]
fn test_a_fresh_library_appears_whole_and_leaves_no_staging() {
    let root = root();
    let library = root.root().join("library");
    assert!(vcs().create_library(&library).unwrap(), "it made one");
    assert_eq!(
        git(&library, &["config", "--local", "--get", "ctxloom.owned"]).trim(),
        "true"
    );
    assert!(slurp(library.join(".gitignore"))
        .lines()
        .any(|l| l == "secrets/"));
    assert_eq!(git(&library, &["log", "--format=%s"]).lines().count(), 1);
    assert!(
        !exists(root.root().join("library.new")),
        "no staging is left"
    );
    assert!(
        !vcs().create_library(&library).unwrap(),
        "a library that is there is left as it is"
    );
}

/// A stale staging directory (a kill before the rename) is replaced, never reused half-built.
#[test]
fn test_a_stale_staging_directory_is_rebuilt_not_reused() {
    let root = root();
    let library = root.root().join("library");
    mkdirs(root.root().join("library.new"));
    git(&root.root().join("library.new"), &["init", "-q"]);
    assert!(vcs().create_library(&library).unwrap());
    assert_eq!(
        git(&library, &["config", "--local", "--get", "ctxloom.owned"]).trim(),
        "true",
        "a repository left by the kill, unmarked, did not become the library"
    );
}

/// A library made inside a human's repository (a dotfiles home) is its own repository, its first
/// revision is its own, and the enclosing repository is not touched.
#[test]
fn test_a_library_made_inside_an_enclosing_repository_is_its_own_and_leaves_it_alone() {
    let root = root();
    let enclosing = root.root().join("dotfiles");
    mkdirs(&enclosing);
    git(&enclosing, &["init", "-q", "-b", "main"]);
    put(enclosing.join("rc"), "x\n");
    git(&enclosing, &["add", "rc"]);
    git(
        &enclosing,
        &[
            "-c",
            "user.name=h",
            "-c",
            "user.email=h@x",
            "commit",
            "-q",
            "-m",
            "mine",
        ],
    );
    let before = git(&enclosing, &["rev-parse", "HEAD"]);
    let library = enclosing.join(".ctxloom/library");
    mkdirs(library.parent().unwrap());
    assert!(vcs().create_library(&library).unwrap());
    let top = git(&library, &["rev-parse", "--show-toplevel"]);
    assert_eq!(
        fs().canonicalize(Path::new(top.trim())).unwrap(),
        fs().canonicalize(&library).unwrap()
    );
    assert_eq!(git(&enclosing, &["rev-parse", "HEAD"]), before);
    assert!(git(&enclosing, &["ls-files"]).lines().all(|l| l == "rc"));
}
