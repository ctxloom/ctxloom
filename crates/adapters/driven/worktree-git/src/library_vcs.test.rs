//! The library's version control over real git in temporary directories:
//! a revision records only the paths of its one step, inside the tree's lock,
//! and only in a repository ctxloom owns.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ctxloom_ports::{Base, Commit, Destination, Integrated, LibraryVcs, Revision, Step};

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
            .map(|(path, oid)| Base {
                path: path.to_string(),
                oid: oid.to_string(),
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
        .record(&dir(&tree), &step("req-a", &[(FILE, &id(b"from a\n"))]))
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
        .record(&dir(&tree), &step("req-b", &[(FILE, &id(b"from b\n"))]))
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
        .record(&dir(&tree), &step("req-1", &[(FILE, &id(b"two\n"))]))
        .unwrap()
        .is_some());
    fs().remove_file(&tree.join(FILE)).unwrap();
    assert!(vcs()
        .record(&dir(&tree), &step("req-2", &[(FILE, "")]))
        .unwrap()
        .is_some());
    put(tree.join(FILE), "back\n");
    assert_eq!(
        vcs()
            .record(&dir(&tree), &step("req-3", &[(FILE, "")]))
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
        left: vec![Base {
            path: moved.to_string(),
            oid: id(b"moved\n"),
        }],
    });
    let revision = vcs()
        .record(&dir(&source), &moving)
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
    assert!(vcs().record(&dir(&source), &moving).unwrap().is_some());
    assert_eq!(git(&human, &["rev-parse", "HEAD"]), before);
}
