//! The library's version control over real git in temporary directories:
//! a revision records only the paths of its one step, inside the tree's lock,
//! and only in a repository ctxloom owns.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ctxloom_ports::{Commit, Destination, Integrated, Left, LibraryVcs, Revision, Step};

/// `record`'s own tree's revision, for a test that asks nothing of the destination's.
trait RecordRevision {
    fn record_revision(
        &self,
        tree: &str,
        step: &Step,
    ) -> Result<Option<Revision>, ctxloom_ports::Failure>;
}

impl<T: LibraryVcs> RecordRevision for T {
    fn record_revision(
        &self,
        tree: &str,
        step: &Step,
    ) -> Result<Option<Revision>, ctxloom_ports::Failure> {
        self.record(tree, step).map(|recorded| recorded.revision)
    }
}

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

/// The content id of `bytes`, as the library keeps it.
fn id(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(bytes))
}

fn step(request: &str, left: &[(&str, &str)]) -> Step {
    Step {
        change: change(
            request,
            &left.iter().map(|(path, _)| *path).collect::<Vec<_>>(),
        ),
        left: left
            .iter()
            .map(|(path, oid)| Left {
                path: path.to_string(),
                oid: oid.to_string(),
                executable: Some(false),
                like: None,
            })
            .collect(),
        destination: None,
    }
}

/// FORCED, in the order the race runs: A replaces a file, B replaces it, A records. A's record
/// finds the file no longer holds what A wrote, so it is refused and records nothing: B's bytes
/// are not committed under A's request. B's own record then commits them under B's.
#[test]
fn test_another_writers_bytes_are_never_recorded_under_this_steps_request() {
    let root = root();
    let tree = library(root.root());
    let before = git(&tree, &["rev-parse", "HEAD"]);
    put(tree.join(FILE), "from a\n");
    put(tree.join(FILE), "from b\n");
    let refused = vcs()
        .record_revision(&dir(&tree), &step("req-a", &[(FILE, &id(b"from a\n"))]))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-step-changed");
    assert_eq!(
        git(&tree, &["rev-parse", "HEAD"]),
        before,
        "nothing recorded"
    );
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("M {FILE}")
    );
    let revision = vcs()
        .record_revision(&dir(&tree), &step("req-b", &[(FILE, &id(b"from b\n"))]))
        .unwrap()
        .expect("b's revision");
    assert_eq!(revision.as_str(), git(&tree, &["rev-parse", "HEAD"]).trim());
    let message = git(&tree, &["log", "-1", "--format=%B"]);
    assert!(message.contains("Ctxloom-Request: req-b"), "{message}");
    assert_eq!(
        git(
            &tree,
            &["show", "HEAD:content/bundles/v2/demo/fragments/a.md"]
        ),
        "from b\n"
    );
}

/// A step whose file holds what it wrote is recorded as a commit is; a removal is recorded while
/// the file is gone, and refused while another writer has put one back.
#[test]
fn test_a_step_is_recorded_while_its_paths_hold_what_it_left() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    assert!(vcs()
        .record_revision(&dir(&tree), &step("req-1", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .is_some());
    fs().remove_file(&tree.join(FILE)).unwrap();
    assert!(vcs()
        .record_revision(&dir(&tree), &step("req-2", &[(FILE, "")]))
        .unwrap()
        .is_some());
    put(tree.join(FILE), "back\n");
    assert_eq!(
        vcs()
            .record_revision(&dir(&tree), &step("req-3", &[(FILE, "")]))
            .unwrap_err()
            .code(),
        "worktree-git-step-changed"
    );
}

/// A move out of one tree lands in another: the step is recorded in the destination tree too,
/// naming the same request, the source first; a destination that is no repository ctxloom owns
/// is left alone and is no failure.
#[test]
fn test_a_move_into_another_tree_is_recorded_in_both() {
    let root = root();
    let source = library(root.root());
    let target_root = root.root().join("other");
    mkdirs(&target_root);
    let target = library(&target_root);
    let moved = "content/bundles/v2/demo/fragments/moved.md";
    fs().remove_file(&source.join(FILE)).unwrap();
    put(target.join(moved), "moved\n");
    let mut moving = step("req-m", &[(FILE, "")]);
    moving.destination = Some(Destination {
        tree: dir(&target),
        change: change("req-m", &[moved]),
        left: vec![Left {
            path: moved.to_string(),
            oid: id(b"moved\n"),
            executable: Some(false),
            like: None,
        }],
    });
    let revision = vcs()
        .record_revision(&dir(&source), &moving)
        .unwrap()
        .expect("the source's");
    assert_eq!(
        revision.as_str(),
        git(&source, &["rev-parse", "HEAD"]).trim()
    );
    assert_eq!(
        git(&source, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        FILE
    );
    assert_eq!(
        git(&target, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        moved
    );
    assert!(git(&target, &["log", "-1", "--format=%B"]).contains("Ctxloom-Request: req-m"));
    // A destination the human made is theirs.
    let human_root = root.root().join("theirs");
    mkdirs(&human_root);
    let human = human_library(&human_root);
    put(source.join(FILE), "again\n");
    git(&source, &["add", "-A"]);
    git(&source, &["commit", "-q", "-m", "again"]);
    fs().remove_file(&source.join(FILE)).unwrap();
    put(human.join(moved), "moved\n");
    let before = git(&human, &["rev-parse", "HEAD"]);
    let mut moving = step("req-n", &[(FILE, "")]);
    moving.destination = Some(Destination {
        tree: dir(&human),
        change: change("req-n", &[moved]),
        left: Vec::new(),
    });
    assert!(vcs()
        .record_revision(&dir(&source), &moving)
        .unwrap()
        .is_some());
    assert_eq!(git(&human, &["rev-parse", "HEAD"]), before);
}

/// A file system that replaces `path` the instant the adapter has read it: another writer's replace
/// in the window between the adapter's check of the step's bytes and its commit, forced rather than
/// raced.
#[derive(Debug)]
struct Replacing {
    inner: std::sync::Arc<dyn file_system::Fs>,
    path: PathBuf,
    with: &'static [u8],
    done: std::sync::atomic::AtomicBool,
}

impl file_system::Fs for Replacing {
    fn cwd(&self) -> Result<&Path, file_system::CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let read = self.inner.read(path);
        if path == self.path && !self.done.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.inner
                .write_atomic(
                    &self.path,
                    self.with,
                    file_system::Perms::Exact(os::Mode::from_bits(0o644)),
                )
                .expect("the other writer's bytes land");
        }
        read
    }
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.inner.read_to_string(path)
    }
    fn write_atomic(
        &self,
        path: &Path,
        bytes: &[u8],
        perms: file_system::Perms,
    ) -> std::io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: file_system::Open) -> std::io::Result<std::fs::File> {
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: os::Mode) -> std::io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: os::Mode) -> std::io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<file_system::Entry>> {
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> std::io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> std::io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

/// A file system that runs `then` the first time a file whose name is `when` is removed: something
/// another writer does between the adapter's steps, forced rather than raced.
struct Hooked {
    inner: std::sync::Arc<dyn file_system::Fs>,
    when: &'static str,
    then: Box<dyn Fn() + Send + Sync>,
    done: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Hooked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hooked")
    }
}

impl file_system::Fs for Hooked {
    fn cwd(&self) -> Result<&Path, file_system::CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.inner.read_to_string(path)
    }
    fn write_atomic(
        &self,
        path: &Path,
        bytes: &[u8],
        perms: file_system::Perms,
    ) -> std::io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: file_system::Open) -> std::io::Result<std::fs::File> {
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: os::Mode) -> std::io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        if path.file_name().is_some_and(|name| name == self.when)
            && !self.done.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            (self.then)();
        }
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: os::Mode) -> std::io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<file_system::Entry>> {
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> std::io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> std::io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

/// FORCED, the window itself: another writer replaces the file the moment the adapter has read and
/// checked the step's bytes. The revision is built from the bytes checked, never from the live
/// tree, so it holds A's bytes under A's request and the other writer's bytes are not in it; they
/// are left as a change, which that writer's own record then commits under its own request.
#[test]
fn test_a_replace_after_the_check_never_enters_the_revision() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "from a\n");
    let racing = GitLibraryVcs::new(
        std::sync::Arc::new(Replacing {
            inner: fs(),
            path: tree.join(FILE),
            with: b"from b\n",
            done: std::sync::atomic::AtomicBool::new(false),
        }),
        Git::on(fs(), env()),
    );
    let revision = racing
        .record_revision(&dir(&tree), &step("req-a", &[(FILE, &id(b"from a\n"))]))
        .unwrap()
        .expect("a's revision");
    assert_eq!(revision.as_str(), git(&tree, &["rev-parse", "HEAD"]).trim());
    assert_eq!(git(&tree, &["show", &format!("HEAD:{FILE}")]), "from a\n");
    assert!(git(&tree, &["log", "-1", "--format=%B"]).contains("Ctxloom-Request: req-a"));
    assert_eq!(
        slurp(tree.join(FILE)),
        "from b\n",
        "b's bytes are in the tree"
    );
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("M {FILE}"),
        "and left as a change, in neither the index nor the revision"
    );
    let b = vcs()
        .record_revision(&dir(&tree), &step("req-b", &[(FILE, &id(b"from b\n"))]))
        .unwrap()
        .expect("b has its own revision");
    assert_ne!(b, revision);
    assert_eq!(git(&tree, &["show", &format!("HEAD:{FILE}")]), "from b\n");
    assert!(git(&tree, &["log", "-1", "--format=%B"]).contains("Ctxloom-Request: req-b"));
}

/// A revision made from checked bytes leaves what was staged beside it staged, and changes only
/// its paths.
#[test]
fn test_a_record_leaves_what_else_was_staged_as_it_was() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    put(tree.join(OTHER), "by hand\n");
    git(&tree, &["add", OTHER]);
    vcs()
        .record_revision(&dir(&tree), &step("req-s", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .expect("a revision");
    assert_eq!(
        git(&tree, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        FILE
    );
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("A  {OTHER}")
    );
}

/// A destination that fails does not lose the source's revision: both outcomes are answered, and a
/// retry still finds the source recorded.
#[test]
fn test_a_destination_failure_leaves_the_sources_revision_in_the_answer() {
    let root = root();
    let source = library(root.root());
    let target_root = root.root().join("other");
    mkdirs(&target_root);
    let target = library(&target_root);
    let moved = "content/bundles/v2/demo/fragments/moved.md";
    fs().remove_file(&source.join(FILE)).unwrap();
    put(target.join(moved), "moved\n");
    let mut moving = step("req-f", &[(FILE, "")]);
    moving.destination = Some(Destination {
        tree: dir(&target),
        change: change("req-f", &[moved]),
        left: vec![Left {
            path: moved.to_string(),
            oid: id(b"not what it holds\n"),
            executable: Some(false),
            like: None,
        }],
    });
    let recorded = vcs().record(&dir(&source), &moving).unwrap();
    let revision = recorded
        .revision
        .expect("the source's revision is answered");
    assert_eq!(
        revision.as_str(),
        git(&source, &["rev-parse", "HEAD"]).trim()
    );
    assert_eq!(
        recorded.destination.unwrap_err().code(),
        "worktree-git-step-changed"
    );
}

/// The executable bit of a revision's file is the plan's: a new executable is recorded as one, a
/// flipped bit is recorded flipped, and a file whose plan says plain is plain whatever mode the
/// tree's file has. The real index follows, so nothing is left to be recorded under another request.
#[test]
fn test_a_files_mode_is_the_plans_and_leaves_nothing_behind() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    let chmod = |mode: &str| {
        std::process::Command::new("chmod")
            .args([mode, &tree.join(OTHER).display().to_string()])
            .status()
            .unwrap();
    };
    let executable = |oid: &str, executable: bool| Step {
        change: change("req-x", &[OTHER]),
        left: vec![Left {
            path: OTHER.to_string(),
            oid: oid.to_string(),
            executable: Some(executable),
            like: None,
        }],
        destination: None,
    };
    let mode_in_head = || {
        git(&tree, &["ls-tree", "HEAD", "--", OTHER])
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    };
    put(tree.join(OTHER), "run me\n");
    chmod("+x");
    vcs()
        .record_revision(&dir(&tree), &executable(&id(b"run me\n"), true))
        .unwrap()
        .expect("a revision");
    assert_eq!(mode_in_head(), "100755", "a new executable");
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        "",
        "nothing left behind"
    );
    chmod("-x");
    vcs()
        .record_revision(&dir(&tree), &executable(&id(b"run me\n"), false))
        .unwrap()
        .expect("a revision for the flipped bit alone");
    assert_eq!(mode_in_head(), "100644", "a flipped bit");
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        "",
        "nothing left behind"
    );
    // The plan says plain: the tree's executable file is recorded plain, and its mode stays a
    // change in the tree for its own writer's record, never silently another request's.
    chmod("+x");
    let head = git(&tree, &["rev-parse", "HEAD"]);
    let again = vcs()
        .record_revision(&dir(&tree), &executable(&id(b"run me\n"), false))
        .unwrap()
        .expect("the revision this request already made");
    assert_eq!(again.as_str(), head.trim(), "answered, not made again");
    assert_eq!(head, git(&tree, &["rev-parse", "HEAD"]), "no new revision");
}

/// A compare-and-swap lost: another change moved HEAD after this began and before it was made. The
/// refusal is `head-moved`, not a generic failure; HEAD is where the other change put it and this
/// one's files stay in the tree; a record again then succeeds.
#[test]
fn test_a_head_that_moved_while_a_revision_was_made_is_refused_head_moved() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    let moved_to = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let (hook_tree, seen) = (tree.clone(), std::sync::Arc::clone(&moved_to));
    let racing = GitLibraryVcs::new(
        std::sync::Arc::new(Hooked {
            inner: fs(),
            when: "ctxloom-record.index",
            then: Box::new(move || {
                git(
                    &hook_tree,
                    &["commit", "-q", "--allow-empty", "-m", "another change"],
                );
                *seen.lock().unwrap() = git(&hook_tree, &["rev-parse", "HEAD"]);
            }),
            done: std::sync::atomic::AtomicBool::new(false),
        }),
        Git::on(fs(), env()),
    );
    let refused = racing
        .record_revision(&dir(&tree), &step("req-r", &[(FILE, &id(b"two\n"))]))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-head-moved");
    assert_eq!(
        git(&tree, &["rev-parse", "HEAD"]),
        *moved_to.lock().unwrap(),
        "HEAD is where the other change left it"
    );
    assert_eq!(
        git(&tree, &["status", "--porcelain"]).trim(),
        format!("M {FILE}")
    );
    assert!(vcs()
        .record_revision(&dir(&tree), &step("req-r", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .is_some());
}

/// A revision is never signed, whatever the repository or the user asks.
#[test]
fn test_a_revision_is_unsigned_whatever_git_is_configured_to_do() {
    let root = root();
    let tree = library(root.root());
    git(&tree, &["config", "commit.gpgsign", "true"]);
    git(&tree, &["config", "gpg.program", "/nonexistent/gpg"]);
    put(tree.join(FILE), "two\n");
    assert!(vcs()
        .record_revision(&dir(&tree), &step("req-g", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .is_some());
    assert!(!git(&tree, &["cat-file", "-p", "HEAD"]).contains("gpgsig"));
}

// ------------------------------------------------ a file's mode kept from the revision replaced

const SCRIPT: &str = "content/bundles/v2/demo/skills/s/run.sh";
const MOVED: &str = "content/bundles/v2/demo/skills/s/moved.sh";

/// Commits `path` holding `text` in `tree`, executable or plain.
fn commit_file(tree: &Path, path: &str, text: &str, executable: bool) {
    mkdirs(tree.join(path).parent().unwrap());
    put(tree.join(path), text);
    if executable {
        std::process::Command::new("chmod")
            .args(["+x", &tree.join(path).display().to_string()])
            .status()
            .unwrap();
    }
    git(tree, &["add", "-A"]);
    git(tree, &["commit", "-q", "-m", "a file"]);
}

/// The mode `path` has in `tree`'s HEAD, as git spells it; empty where it is not there.
fn mode_in_head(tree: &Path, path: &str) -> String {
    git(tree, &["ls-tree", "HEAD", "--", path])
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

fn left(path: &str, oid: &str, executable: Option<bool>, like: Option<&str>) -> Left {
    Left {
        path: path.to_string(),
        oid: oid.to_string(),
        executable,
        like: like.map(str::to_string),
    }
}

/// A step that moved `SCRIPT` to `MOVED` inside one tree, the plan saying nothing of the mode.
fn moved_within(executable: Option<bool>) -> Step {
    Step {
        change: change("req-mv", &[SCRIPT, MOVED]),
        left: vec![
            left(SCRIPT, "", None, None),
            left(MOVED, &id(b"echo\n"), executable, Some(SCRIPT)),
        ],
        destination: None,
    }
}

/// An executable skill script moved within a tree stays executable, though the file the move left in the tree is plain: the mode is the replaced revision's at where it came from.
#[test]
fn test_an_executable_moved_within_a_tree_stays_executable() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    commit_file(&tree, SCRIPT, "echo\n", true);
    fs().remove_file(&tree.join(SCRIPT)).unwrap();
    put(tree.join(MOVED), "echo\n");
    vcs()
        .record_revision(&dir(&tree), &moved_within(None))
        .unwrap()
        .expect("a revision");
    assert_eq!(mode_in_head(&tree, MOVED), "100755");
    assert_eq!(mode_in_head(&tree, SCRIPT), "", "gone from where it was");
}

/// A script moved across trees stays executable at the destination: the mode is read from the SOURCE tree's replaced revision, taken before the source's own record removes the path.
#[test]
fn test_an_executable_moved_across_trees_stays_executable_at_the_destination() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let source = library(root.root());
    let other = root.root().join("other");
    mkdirs(&other);
    let target = library(&other);
    commit_file(&source, SCRIPT, "echo\n", true);
    fs().remove_file(&source.join(SCRIPT)).unwrap();
    mkdirs(target.join(MOVED).parent().unwrap());
    put(target.join(MOVED), "echo\n");
    let mut moving = Step {
        change: change("req-x", &[SCRIPT]),
        left: vec![left(SCRIPT, "", None, None)],
        destination: None,
    };
    moving.destination = Some(Destination {
        tree: dir(&target),
        change: change("req-x", &[MOVED]),
        left: vec![left(MOVED, &id(b"echo\n"), None, Some(SCRIPT))],
    });
    let recorded = vcs().record(&dir(&source), &moving).unwrap();
    assert!(recorded.revision.is_some());
    assert!(recorded.destination.unwrap().is_some());
    assert_eq!(mode_in_head(&target, MOVED), "100755");
}

/// A plain file moved stays plain, and a file the replaced revision never held is plain.
#[test]
fn test_a_plain_file_moved_stays_plain() {
    let root = root();
    let tree = library(root.root());
    commit_file(&tree, SCRIPT, "echo\n", false);
    fs().remove_file(&tree.join(SCRIPT)).unwrap();
    put(tree.join(MOVED), "echo\n");
    vcs()
        .record_revision(&dir(&tree), &moved_within(None))
        .unwrap()
        .expect("a revision");
    assert_eq!(mode_in_head(&tree, MOVED), "100644");
    let new = "content/bundles/v2/demo/fragments/new.md";
    put(tree.join(new), "new\n");
    let step = Step {
        change: change("req-n", &[new]),
        left: vec![left(new, &id(b"new\n"), None, None)],
        destination: None,
    };
    vcs().record_revision(&dir(&tree), &step).unwrap().unwrap();
    assert_eq!(mode_in_head(&tree, new), "100644");
}

/// A mode the plan states wins over the replaced revision's, either way.
#[test]
fn test_a_mode_the_plan_states_wins_over_the_replaced_revisions() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    commit_file(&tree, SCRIPT, "echo\n", true);
    fs().remove_file(&tree.join(SCRIPT)).unwrap();
    put(tree.join(MOVED), "echo\n");
    vcs()
        .record_revision(&dir(&tree), &moved_within(Some(false)))
        .unwrap()
        .expect("a revision");
    assert_eq!(mode_in_head(&tree, MOVED), "100644", "the plan says plain");
    let flipped = Step {
        change: change("req-up", &[MOVED]),
        left: vec![left(MOVED, &id(b"echo\n"), Some(true), None)],
        destination: None,
    };
    assert!(vcs()
        .record_revision(&dir(&tree), &flipped)
        .unwrap()
        .is_some());
    assert_eq!(
        mode_in_head(&tree, MOVED),
        "100755",
        "the plan says executable"
    );
}

/// A file replaced in place keeps the executable bit the replaced revision gave it when the plan says nothing, whatever mode the live file has.
#[test]
fn test_a_file_replaced_in_place_keeps_its_replaced_mode() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let tree = library(root.root());
    commit_file(&tree, SCRIPT, "echo\n", true);
    std::process::Command::new("chmod")
        .args(["-x", &tree.join(SCRIPT).display().to_string()])
        .status()
        .unwrap();
    put(tree.join(SCRIPT), "echo two\n");
    let step = Step {
        change: change("req-r", &[SCRIPT]),
        left: vec![left(SCRIPT, &id(b"echo two\n"), None, None)],
        destination: None,
    };
    vcs().record_revision(&dir(&tree), &step).unwrap().unwrap();
    assert_eq!(mode_in_head(&tree, SCRIPT), "100755");
}

// ------------------------------------------------ what a record cannot know, said and not guessed

/// A file moved out of a tree ctxloom does not own, into one it does, arrives with no mode to keep (the source has no revision of ctxloom's to read it from): the destination is not recorded as a plain file, it is refused `mode-unknown`, and nothing is recorded there.
#[test]
fn test_a_move_out_of_an_unowned_tree_is_refused_in_the_destination_not_recorded_plain() {
    if !crate::fixtures::runs_scripts() {
        return;
    }
    let root = root();
    let human = human_library(root.root());
    commit_file(&human, SCRIPT, "echo\n", true);
    let other = root.root().join("other");
    mkdirs(&other);
    let target = library(&other);
    mkdirs(target.join(MOVED).parent().unwrap());
    put(target.join(MOVED), "echo\n");
    let before = git(&target, &["rev-parse", "HEAD"]);
    let mut moving = Step {
        change: change("req-u", &[SCRIPT]),
        left: vec![left(SCRIPT, "", None, None)],
        destination: None,
    };
    moving.destination = Some(Destination {
        tree: dir(&target),
        change: change("req-u", &[MOVED]),
        left: vec![left(MOVED, &id(b"echo\n"), None, Some(SCRIPT))],
    });
    let recorded = vcs().record(&dir(&human), &moving).unwrap();
    assert!(
        recorded.revision.is_none(),
        "the human's tree is not recorded in"
    );
    assert_eq!(
        recorded.destination.unwrap_err().code(),
        "worktree-git-mode-unknown"
    );
    assert_eq!(
        git(&target, &["rev-parse", "HEAD"]),
        before,
        "nothing recorded"
    );
}

/// A mode git cannot be asked for (a path it will not list) fails the record, so the step is recorded with no revision and the failure's code, rather than the file recorded plain.
#[test]
fn test_a_mode_git_cannot_be_asked_for_fails_the_record_not_plain() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    let step = Step {
        change: change("req-bad", &[FILE]),
        left: vec![left(FILE, &id(b"two\n"), None, Some("../outside"))],
        destination: None,
    };
    let before = git(&tree, &["rev-parse", "HEAD"]);
    let failed = vcs().record_revision(&dir(&tree), &step).unwrap_err();
    assert_eq!(failed.code(), "worktree-git-library-vcs");
    assert_eq!(
        git(&tree, &["rev-parse", "HEAD"]),
        before,
        "nothing recorded"
    );
}

/// A step killed after its record and resumed gives the same bytes to record again: the record answers the revision the first made (the head, which names this request and holds these paths), not none.
#[test]
fn test_a_record_resumed_after_it_was_made_answers_the_revision_it_made() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    let step = step("req-resume", &[(FILE, &id(b"two\n"))]);
    let first = vcs()
        .record_revision(&dir(&tree), &step)
        .unwrap()
        .expect("made");
    let again = vcs()
        .record_revision(&dir(&tree), &step)
        .unwrap()
        .expect("the resumed record answers it");
    assert_eq!(again, first);
    assert_eq!(
        git(&tree, &["rev-list", "--count", "HEAD"]).trim(),
        "2",
        "no second commit"
    );
}

/// Another request's revision at the head is no answer: the same bytes recorded under a different request find nothing to record and answer none.
#[test]
fn test_a_record_of_bytes_another_request_recorded_answers_none() {
    let root = root();
    let tree = library(root.root());
    put(tree.join(FILE), "two\n");
    vcs()
        .record_revision(&dir(&tree), &step("req-a", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .expect("made");
    let other = vcs()
        .record_revision(&dir(&tree), &step("req-b", &[(FILE, &id(b"two\n"))]))
        .unwrap();
    assert!(other.is_none());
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
