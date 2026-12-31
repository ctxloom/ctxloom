//! Real git in temporary repositories, a temporary HOME and no user
//! configuration: no hooks, no signing, no templates.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{
    Closed, IgnoredRule, KeptBecause, NoTree, Placement, TreeAnswer, TreeError, WorkerSite,
    WorkerTrees,
};

use super::GitWorkerTrees;

struct World {
    root: TestDir,
    git: Runner,
    fs: Arc<dyn Fs>,
    trees: GitWorkerTrees,
}

fn world() -> World {
    world_with(&[])
}

/// A world whose git is run with `more` in its environment, as the daemon's is with its logins.
fn world_with(more: &[(&str, &str)]) -> World {
    let root = TestDir::new("worker-tree");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let home = root.path().join("home");
    let templates = root.path().join("templates");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    fs.create_dir_all(&templates, Mode::DIR).unwrap();
    let process = EnvSnapshot::from_process();
    let path = process.var("PATH").unwrap_or_default().to_os_string();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.clone().into_os_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_SYSTEM".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_TEMPLATE_DIR".into(), templates.into_os_string()),
        ("GIT_AUTHOR_NAME".into(), "t".into()),
        ("GIT_AUTHOR_EMAIL".into(), "t@example.invalid".into()),
        ("GIT_COMMITTER_NAME".into(), "t".into()),
        ("GIT_COMMITTER_EMAIL".into(), "t@example.invalid".into()),
    ];
    let mut vars = vars;
    vars.extend(more.iter().map(|(k, v)| ((*k).into(), (*v).into())));
    let env = Arc::new(EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(root.path().to_path_buf()),
        root.path().to_path_buf(),
        vars,
    ));
    let git = Runner::new("git", Duration::from_secs(30), env);
    let trees = GitWorkerTrees::new(git.clone(), fs.clone());
    World {
        root,
        git,
        fs,
        trees,
    }
}

impl World {
    fn dir(&self, name: &str) -> PathBuf {
        let d = self.root.path().join(name);
        self.mkdir(&d);
        d
    }

    fn run(&self, dir: &Path, args: &[&str]) -> String {
        match self.git.run(&Invocation::new(Some(dir), args)) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} in {}: {e:?}", dir.display()),
        }
    }

    fn fails(&self, dir: &Path, args: &[&str]) -> bool {
        self.git.run(&Invocation::new(Some(dir), args)).is_err()
    }

    fn mkdir(&self, path: &Path) {
        self.fs.create_dir_all(path, Mode::DIR).unwrap();
    }

    fn read(&self, path: &Path) -> String {
        self.fs.read_to_string(path).unwrap()
    }

    fn exists(&self, path: &Path) -> bool {
        self.fs.exists(path).unwrap()
    }

    fn rmfile(&self, path: &Path) {
        self.fs.remove_file(path).unwrap();
    }

    fn rmdir(&self, path: &Path) {
        self.fs.remove_dir_all(path).unwrap();
    }

    fn put(&self, path: &Path, text: &str) {
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::FILE))
            .unwrap();
    }

    /// A repository "proj" with one commit holding "a.txt".
    fn project(&self) -> PathBuf {
        let p = self.dir("proj");
        self.run(&p, &["init", "-q", "-b", "main"]);
        self.put(&p.join("a.txt"), "a\n");
        self.run(&p, &["add", "a.txt"]);
        self.run(&p, &["commit", "-q", "-m", "first"]);
        p
    }

    fn site(&self, worker: &str, orchestrator: &Path) -> WorkerSite {
        WorkerSite {
            worker: worker.to_string(),
            orchestrator_dir: orchestrator.to_path_buf(),
            trees_dir: self.root.path().join("data").join("trees"),
        }
    }

    fn tree(&self, site: &WorkerSite) -> tree_ports::WorkerTree {
        match self.trees.make(site, Placement::OwnTree).unwrap() {
            TreeAnswer::Tree(t) => t,
            other => panic!("expected a tree, got {other:?}"),
        }
    }

    fn head(&self, dir: &Path) -> String {
        self.run(dir, &["rev-parse", "HEAD"])
    }

    fn commit_all(&self, dir: &Path, msg: &str) {
        self.run(dir, &["add", "-A"]);
        self.run(dir, &["commit", "-q", "-m", msg]);
    }
}

const AMBER: &str = "amber-quiet-heron";

// WORKER-TREE-001: two children that write the same file do not meet.
#[test]
fn two_children_get_two_folders_on_two_new_branches_at_the_orchestrators_commit() {
    let w = world();
    let proj = w.project();
    let base = w.head(&proj);
    let one = w.tree(&w.site("brisk-copper-moth", &proj));
    let two = w.tree(&w.site("calm-silver-fox", &proj));
    assert_ne!(one.folder, two.folder);
    assert_ne!(one.branch, two.branch);
    for t in [&one, &two] {
        assert_eq!(t.base, base);
        assert_eq!(w.head(&t.folder), base);
        assert_eq!(
            w.run(&t.folder, &["symbolic-ref", "--short", "HEAD"]),
            t.branch
        );
        assert!(t.left_out.is_empty());
        assert!(t.folder.starts_with(w.root.path().join("data")));
    }
    w.put(&one.folder.join("notes.md"), "one\n");
    w.put(&two.folder.join("notes.md"), "two\n");
    assert_eq!(w.read(&one.folder.join("notes.md")), "one\n");
    assert_eq!(w.read(&two.folder.join("notes.md")), "two\n");
    assert!(!w.exists(&proj.join("notes.md")));
    assert_eq!(w.head(&proj), base);
}

#[test]
fn what_is_not_committed_is_left_out_and_named() {
    let w = world();
    let proj = w.project();
    w.put(&proj.join("a.txt"), "changed\n");
    w.put(&proj.join("new.txt"), "new\n");
    w.put(&proj.join("staged.txt"), "staged\n");
    w.run(&proj, &["add", "staged.txt"]);
    w.put(&proj.join(".gitignore"), "target/\n");
    w.run(&proj, &["add", ".gitignore"]);
    w.mkdir(&proj.join("target"));
    w.put(&proj.join("target/out.o"), "o\n");
    let t = w.tree(&w.site(AMBER, &proj));
    assert_eq!(w.read(&t.folder.join("a.txt")), "a\n");
    assert!(!w.exists(&t.folder.join("new.txt")));
    let mut left = t.left_out.clone();
    left.sort();
    assert_eq!(left, [".gitignore", "a.txt", "new.txt", "staged.txt"]);
}

#[test]
fn a_renamed_file_is_named_once() {
    let w = world();
    let proj = w.project();
    w.run(&proj, &["mv", "a.txt", "b.txt"]);
    let t = w.tree(&w.site(AMBER, &proj));
    assert_eq!(t.left_out, ["b.txt"]);
}

#[test]
fn a_role_that_says_same_folder_gets_no_tree_and_nothing_is_made() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let answer = w.trees.make(&site, Placement::SameFolder).unwrap();
    assert_eq!(answer, TreeAnswer::NoTree(NoTree::RoleSaysSameFolder));
    assert!(!w.exists(&site.trees_dir));
    assert!(w.fails(
        &proj,
        &[
            "rev-parse",
            "--verify",
            "-q",
            "refs/heads/ctxloom/amber-quiet-heron"
        ]
    ));
}

#[test]
fn a_project_without_version_control_gets_no_tree() {
    let w = world();
    let plain = w.dir("plain");
    let answer = w
        .trees
        .make(&w.site(AMBER, &plain), Placement::OwnTree)
        .unwrap();
    assert_eq!(answer, TreeAnswer::NoTree(NoTree::NoVersionControl));
}

#[test]
fn a_repository_without_a_commit_gets_no_tree() {
    let w = world();
    let proj = w.dir("empty");
    w.run(&proj, &["init", "-q", "-b", "main"]);
    let answer = w
        .trees
        .make(&w.site(AMBER, &proj), Placement::OwnTree)
        .unwrap();
    assert_eq!(answer, TreeAnswer::NoTree(NoTree::NoCommitYet));
}

#[test]
fn an_orchestrator_in_a_subfolder_has_its_child_start_in_the_same_subfolder() {
    let w = world();
    let proj = w.project();
    w.mkdir(&proj.join("sub/deep"));
    w.put(&proj.join("sub/deep/f.txt"), "f\n");
    w.commit_all(&proj, "sub");
    let t = w.tree(&w.site(AMBER, &proj.join("sub/deep")));
    assert_eq!(t.work_dir, t.folder.join("sub/deep"));
    assert!(w.exists(&t.work_dir.join("f.txt")));
}

#[test]
fn an_orchestrator_that_is_itself_in_a_worktree_gets_a_tree_outside_both() {
    let w = world();
    let proj = w.project();
    let mine = w.site("mine-parent-worker", &proj);
    let parent = w.tree(&mine);
    w.put(&parent.folder.join("p.txt"), "p\n");
    w.commit_all(&parent.folder, "p");
    let child = w.tree(&w.site(AMBER, &parent.folder));
    assert_eq!(child.base, w.head(&parent.folder));
    assert_ne!(child.base, w.head(&proj));
    assert!(w.exists(&child.folder.join("p.txt")));
    assert!(!child.folder.starts_with(&parent.folder));
    assert!(!child.folder.starts_with(&proj));
}

#[test]
fn an_orchestrator_on_a_detached_head_gives_its_commit_as_base() {
    let w = world();
    let proj = w.project();
    let first = w.head(&proj);
    w.put(&proj.join("b.txt"), "b\n");
    w.commit_all(&proj, "second");
    w.run(&proj, &["checkout", "-q", "--detach", &first]);
    let t = w.tree(&w.site(AMBER, &proj));
    assert_eq!(t.base, first);
    assert_eq!(
        w.run(&t.folder, &["symbolic-ref", "--short", "HEAD"]),
        t.branch
    );
}

#[test]
fn making_a_tree_again_for_the_same_worker_answers_the_same_tree() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let first = w.tree(&site);
    // The orchestrator moves on, and the child commits: the answer does not.
    w.put(&proj.join("later.txt"), "x\n");
    w.commit_all(&proj, "later");
    w.put(&first.folder.join("mine.txt"), "m\n");
    w.commit_all(&first.folder, "mine");
    let again = w.tree(&site);
    assert_eq!(again.folder, first.folder);
    assert_eq!(again.branch, first.branch);
    assert_eq!(again.base, first.base);
    assert!(w.exists(&again.folder.join("mine.txt")));
}

#[test]
fn a_folder_deleted_by_hand_is_made_again_on_the_same_branch_with_its_commits() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let first = w.tree(&site);
    w.put(&first.folder.join("mine.txt"), "m\n");
    w.commit_all(&first.folder, "mine");
    w.rmdir(&first.folder);
    let again = w.tree(&site);
    assert_eq!(again.folder, first.folder);
    assert_eq!(again.base, first.base);
    assert!(w.exists(&again.folder.join("mine.txt")));
}

#[test]
fn a_folder_that_is_not_the_workers_tree_is_refused_and_left_alone() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    w.mkdir(&site.folder());
    w.put(&site.folder().join("precious.txt"), "p\n");
    let err = w.trees.make(&site, Placement::OwnTree).unwrap_err();
    assert!(matches!(err, TreeError::Occupied { .. }), "{err:?}");
    assert!(w.exists(&site.folder().join("precious.txt")));
}

#[test]
fn trees_kept_inside_a_repository_are_refused() {
    let w = world();
    let proj = w.project();
    let mut site = w.site(AMBER, &proj);
    site.trees_dir = proj.join("data/trees");
    let err = w.trees.make(&site, Placement::OwnTree).unwrap_err();
    assert!(
        matches!(err, TreeError::TreesInRepository { .. }),
        "{err:?}"
    );
    assert!(!w.exists(&proj.join("data")));
}

#[test]
fn a_worker_name_that_is_not_a_folder_name_is_refused_before_git_runs() {
    let w = world();
    let proj = w.project();
    for bad in ["../x", "a/b", "-x", ""] {
        let err = w
            .trees
            .make(&w.site(bad, &proj), Placement::OwnTree)
            .unwrap_err();
        assert!(
            matches!(err, TreeError::InvalidWorker { .. }),
            "{bad}: {err:?}"
        );
        let err = w.trees.close(&w.site(bad, &proj)).unwrap_err();
        assert!(
            matches!(err, TreeError::InvalidWorker { .. }),
            "{bad}: {err:?}"
        );
    }
}

// WORKER-TREE-002
#[test]
fn a_child_that_committed_everything_leaves_its_branch_and_loses_its_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.put(&t.folder.join("done.md"), "done\n");
    w.commit_all(&t.folder, "work");
    let tip = w.head(&t.folder);
    let closed = w.trees.close(&site).unwrap();
    assert_eq!(
        closed,
        Closed::Removed {
            folder: t.folder.clone(),
            branch: t.branch.clone()
        }
    );
    assert!(!w.exists(&t.folder));
    assert_eq!(w.run(&proj, &["rev-parse", &t.branch]), tip);
    assert!(!w
        .run(&proj, &["worktree", "list"])
        .contains("brisk-copper-moth"));
}

fn kept_files(closed: Closed) -> Vec<String> {
    match closed {
        Closed::Kept {
            because: KeptBecause::Unsaved { mut files },
            ..
        } => {
            files.sort();
            files
        }
        other => panic!("expected kept as unsaved, got {other:?}"),
    }
}

#[test]
fn what_a_child_has_not_committed_stays_where_it_is() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.put(&t.folder.join("a.txt"), "edited\n");
    w.put(&t.folder.join("untracked.txt"), "u\n");
    let closed = w.trees.close(&site).unwrap();
    assert_eq!(closed.folder(), t.folder);
    assert_eq!(kept_files(closed), ["a.txt", "untracked.txt"]);
    assert_eq!(w.read(&t.folder.join("a.txt")), "edited\n");
    assert!(w.exists(&t.folder.join("untracked.txt")));
    assert!(w
        .run(&proj, &["branch", "--list", &t.branch])
        .contains(&t.branch));
}

#[test]
fn an_untracked_file_alone_keeps_the_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.put(&t.folder.join("only.txt"), "u\n");
    assert_eq!(kept_files(w.trees.close(&site).unwrap()), ["only.txt"]);
}

#[test]
fn ignored_build_output_does_not_keep_the_folder() {
    let w = world();
    let proj = w.project();
    w.put(&proj.join(".gitignore"), "target/\n");
    w.commit_all(&proj, "ignore");
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.mkdir(&t.folder.join("target"));
    w.put(&t.folder.join("target/out.o"), "o\n");
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    assert!(!w.exists(&t.folder));
}

/// A tree of "brisk-copper-moth" whose repository ignores keys, local settings and the usual build folders, with all committed.
fn tree_that_ignores(w: &World, patterns: &str) -> (WorkerSite, tree_ports::WorkerTree) {
    let proj = w.project();
    w.put(&proj.join(".gitignore"), patterns);
    w.commit_all(&proj, "ignore");
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    (site, t)
}

fn small_ignored(closed: Closed) -> Vec<String> {
    match closed {
        Closed::Kept {
            because: KeptBecause::SmallIgnored { mut files },
            ..
        } => {
            files.sort();
            files
        }
        other => panic!("expected kept for small ignored files, got {other:?}"),
    }
}

#[test]
fn a_small_ignored_file_outside_the_build_folders_keeps_the_folder_and_is_named() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.key\ntarget/\n");
    w.put(&t.folder.join("deploy.key"), "secret\n");
    w.mkdir(&t.folder.join("target"));
    w.put(&t.folder.join("target/out.o"), "o\n");
    let closed = w.trees.close(&site).unwrap();
    assert_eq!(closed.folder(), t.folder);
    assert_eq!(small_ignored(closed), ["deploy.key"]);
    assert_eq!(w.read(&t.folder.join("deploy.key")), "secret\n");
}

#[test]
fn what_is_ignored_in_a_build_folder_at_any_depth_goes_with_the_folder() {
    let w = world();
    let (site, t) = tree_that_ignores(
        &w,
        "target/\nnode_modules/\ndist/\nbuild/\n.venv/\n__pycache__/\n",
    );
    for dir in [
        "a/b/target",
        "node_modules",
        "dist",
        "build",
        ".venv",
        "x/__pycache__",
    ] {
        w.mkdir(&t.folder.join(dir));
        w.put(&t.folder.join(dir).join("f.bin"), "x\n");
    }
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    assert!(!w.exists(&t.folder));
}

#[test]
fn the_files_of_an_ignored_folder_that_is_no_build_folder_are_named_one_by_one() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "secrets/\n");
    w.mkdir(&t.folder.join("secrets/deep"));
    w.put(&t.folder.join("secrets/one.key"), "1\n");
    w.put(&t.folder.join("secrets/deep/two.key"), "2\n");
    assert_eq!(
        small_ignored(w.trees.close(&site).unwrap()),
        ["secrets/deep/two.key", "secrets/one.key"]
    );
}

#[test]
fn each_ignored_file_is_judged_by_itself_and_a_small_one_keeps_the_folder_beside_a_large_one() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.dat\n*.key\n");
    // The log alone is over the size; the key is small and must not go with it.
    w.put(&t.folder.join("big.dat"), &"x".repeat(11));
    w.put(&t.folder.join("deploy.key"), "k\n");
    let rule = IgnoredRule {
        max_bytes: 10,
        ..IgnoredRule::default()
    };
    assert_eq!(
        small_ignored(w.trees.close_with(&site, &rule).unwrap()),
        ["deploy.key"]
    );
    assert!(w.exists(&t.folder.join("deploy.key")));
}

#[test]
fn ignored_files_that_are_each_large_go_with_the_folder() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.dat\n");
    w.put(&t.folder.join("one.dat"), &"x".repeat(11));
    w.put(&t.folder.join("two.dat"), &"x".repeat(11));
    let rule = IgnoredRule {
        max_bytes: 10,
        ..IgnoredRule::default()
    };
    assert!(matches!(
        w.trees.close_with(&site, &rule).unwrap(),
        Closed::Removed { .. }
    ));
    assert!(!w.exists(&t.folder));
}

#[test]
fn many_small_ignored_files_that_are_together_over_the_size_keep_the_folder() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.dat\n");
    w.put(&t.folder.join("one.dat"), &"x".repeat(6));
    w.put(&t.folder.join("two.dat"), &"x".repeat(5));
    let rule = IgnoredRule {
        max_bytes: 10,
        ..IgnoredRule::default()
    };
    assert_eq!(
        small_ignored(w.trees.close_with(&site, &rule).unwrap()),
        ["one.dat", "two.dat"]
    );
}

#[test]
fn a_file_exactly_the_size_keeps_the_folder() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.dat\n");
    w.put(&t.folder.join("one.dat"), &"x".repeat(10));
    let rule = IgnoredRule {
        max_bytes: 10,
        ..IgnoredRule::default()
    };
    assert_eq!(
        small_ignored(w.trees.close_with(&site, &rule).unwrap()),
        ["one.dat"]
    );
}

#[test]
fn an_ignored_file_deep_in_an_untracked_folder_is_named_once() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.key\n");
    w.mkdir(&t.folder.join("new/sub"));
    w.put(&t.folder.join("new/sub/a.key"), "k\n");
    assert_eq!(
        small_ignored(w.trees.close(&site).unwrap()),
        ["new/sub/a.key"]
    );
}

#[test]
fn a_file_under_the_size_in_an_untracked_folder_is_not_counted_more_than_once() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.key\n");
    w.mkdir(&t.folder.join("new/sub"));
    w.put(&t.folder.join("new/sub/a.key"), &"x".repeat(8));
    let rule = IgnoredRule {
        max_bytes: 10,
        ..IgnoredRule::default()
    };
    // Listed at three folder levels, it is still one file of 8 bytes.
    assert_eq!(
        small_ignored(w.trees.close_with(&site, &rule).unwrap()),
        ["new/sub/a.key"]
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test takes the right to read a folder of its own away, and gives it back"
)]
fn ignored_files_that_cannot_be_read_keep_the_folder() {
    use std::os::unix::fs::PermissionsExt;
    let w = world();
    let (site, t) = tree_that_ignores(&w, "secrets/\n");
    w.mkdir(&t.folder.join("secrets"));
    w.put(&t.folder.join("secrets/one.key"), "1\n");
    let dir = t.folder.join("secrets");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let closed = w.trees.close(&site);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    match closed.unwrap() {
        Closed::Kept {
            because: KeptBecause::GitRefused { why },
            ..
        } => assert!(why.contains("could not be read"), "{why}"),
        other => panic!("expected kept, got {other:?}"),
    }
    assert!(w.exists(&t.folder.join("secrets/one.key")));
}

#[test]
fn when_the_settings_cannot_be_read_anything_ignored_keeps_the_folder_and_the_answer_says_why() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "target/\n");
    // Build output alone goes with the folder by the usual rule; with the settings unread nothing is known to be build output.
    w.mkdir(&t.folder.join("target"));
    w.put(&t.folder.join("target/out.o"), "o\n");
    let rule = IgnoredRule {
        settings_unreadable: true,
        ..IgnoredRule::default()
    };
    match w.trees.close_with(&site, &rule).unwrap() {
        Closed::Kept {
            because: KeptBecause::GitRefused { why },
            ..
        } => assert!(why.contains("settings"), "{why}"),
        other => panic!("expected kept, got {other:?}"),
    }
    assert!(w.exists(&t.folder.join("target/out.o")));
}

#[test]
fn when_the_settings_cannot_be_read_a_folder_with_nothing_ignored_still_goes() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    let rule = IgnoredRule {
        settings_unreadable: true,
        ..IgnoredRule::default()
    };
    assert!(matches!(
        w.trees.close_with(&site, &rule).unwrap(),
        Closed::Removed { .. }
    ));
    assert!(!w.exists(&t.folder));
}

#[test]
fn the_build_folders_are_the_rules_own() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "cache/\ntarget/\n");
    w.mkdir(&t.folder.join("cache"));
    w.put(&t.folder.join("cache/f"), "x\n");
    w.mkdir(&t.folder.join("target"));
    w.put(&t.folder.join("target/g"), "x\n");
    let rule = IgnoredRule {
        build_folders: vec!["cache".to_owned()],
        ..IgnoredRule::default()
    };
    // `cache` is build output now, and `target` is not.
    assert_eq!(
        small_ignored(w.trees.close_with(&site, &rule).unwrap()),
        ["target/g"]
    );
}

#[test]
fn a_file_that_is_changed_keeps_the_folder_as_unsaved_before_ignored_ones_are_looked_at() {
    let w = world();
    let (site, t) = tree_that_ignores(&w, "*.key\n");
    w.put(&t.folder.join("deploy.key"), "secret\n");
    w.put(&t.folder.join("new.txt"), "n\n");
    assert_eq!(kept_files(w.trees.close(&site).unwrap()), ["new.txt"]);
}

#[test]
fn a_changed_file_that_git_was_told_not_to_look_at_keeps_the_folder() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let w = world();
        let proj = w.project();
        let site = w.site("brisk-copper-moth", &proj);
        let t = w.tree(&site);
        w.run(&t.folder, &["update-index", flag, "a.txt"]);
        w.put(&t.folder.join("a.txt"), "changed\n");
        assert!(
            w.run(&t.folder, &["status", "--porcelain"]).is_empty(),
            "{flag}: git status is silent"
        );
        assert_eq!(
            kept_files(w.trees.close(&site).unwrap()),
            ["a.txt"],
            "{flag}"
        );
        assert_eq!(w.read(&t.folder.join("a.txt")), "changed\n");
    }
}

#[test]
fn a_file_that_git_was_told_not_to_look_at_and_is_as_committed_goes_with_the_folder() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let w = world();
        let proj = w.project();
        let site = w.site("brisk-copper-moth", &proj);
        let t = w.tree(&site);
        w.run(&t.folder, &["update-index", flag, "a.txt"]);
        assert!(
            matches!(w.trees.close(&site).unwrap(), Closed::Removed { .. }),
            "{flag}"
        );
        assert!(!w.exists(&t.folder));
    }
}

#[test]
fn a_file_that_is_left_out_of_a_sparse_checkout_is_no_change() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.run(&t.folder, &["update-index", "--skip-worktree", "a.txt"]);
    w.rmfile(&t.folder.join("a.txt"));
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
}

#[test]
fn a_file_that_was_assumed_unchanged_and_deleted_keeps_the_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.run(&t.folder, &["update-index", "--assume-unchanged", "a.txt"]);
    w.rmfile(&t.folder.join("a.txt"));
    assert_eq!(kept_files(w.trees.close(&site).unwrap()), ["a.txt"]);
}

#[test]
fn a_nested_repository_keeps_the_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    let nested = t.folder.join("vendor/lib");
    w.mkdir(&nested);
    w.run(&nested, &["init", "-q", "-b", "main"]);
    w.put(&nested.join("x.txt"), "x\n");
    w.commit_all(&nested, "x");
    let closed = w.trees.close(&site).unwrap();
    assert_eq!(kept_files(closed), ["vendor/lib/"]);
    assert!(w.exists(&nested.join("x.txt")));
}

#[test]
fn commits_made_on_a_detached_head_that_nothing_holds_keep_the_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.run(&t.folder, &["checkout", "-q", "--detach"]);
    w.put(&t.folder.join("lost.txt"), "l\n");
    w.commit_all(&t.folder, "on no branch");
    let head = w.head(&t.folder);
    match w.trees.close(&site).unwrap() {
        Closed::Kept {
            because: KeptBecause::DetachedCommits { head: h },
            ..
        } => assert_eq!(h, head),
        other => panic!("{other:?}"),
    }
    assert!(w.exists(&t.folder.join("lost.txt")));
}

#[test]
fn a_detached_head_that_a_branch_holds_does_not_keep_the_folder() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.run(&t.folder, &["checkout", "-q", "--detach"]);
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
}

#[test]
fn a_checked_out_submodule_keeps_the_folder_and_is_named() {
    let w = world();
    let sub = w.dir("subrepo");
    w.run(&sub, &["init", "-q", "-b", "main"]);
    w.put(&sub.join("s.txt"), "s\n");
    w.commit_all(&sub, "s");
    let proj = w.project();
    w.run(
        &proj,
        &["submodule", "add", "-q", sub.to_str().unwrap(), "vendor"],
    );
    w.commit_all(&proj, "add the submodule");
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.run(&t.folder, &["submodule", "update", "-q", "--init"]);
    assert!(w.exists(&t.folder.join("vendor/s.txt")));
    match w.trees.close(&site).unwrap() {
        // A repository inside the tree is not entered by a status of ours; the tree stays and the folder is named.
        Closed::Kept {
            because: KeptBecause::Unsaved { files },
            ..
        } => assert_eq!(files, ["vendor"]),
        other => panic!("{other:?}"),
    }
    assert!(w.exists(&t.folder.join("vendor/s.txt")));
}

#[test]
fn closing_a_folder_that_somebody_deleted_clears_only_its_own_registration() {
    let w = world();
    let proj = w.project();
    let mine = w.site("brisk-copper-moth", &proj);
    let other = w.site("calm-silver-fox", &proj);
    let t = w.tree(&mine);
    let o = w.tree(&other);
    w.rmdir(&t.folder);
    w.rmdir(&o.folder);
    let closed = w.trees.close(&mine).unwrap();
    assert_eq!(
        closed,
        Closed::AlreadyGone {
            folder: t.folder.clone(),
            branch: t.branch.clone()
        }
    );
    let listed = w.run(&proj, &["worktree", "list"]);
    assert!(!listed.contains("brisk-copper-moth"), "{listed}");
    assert!(listed.contains("calm-silver-fox"), "{listed}");
    assert!(w
        .run(&proj, &["branch", "--list", &t.branch])
        .contains(&t.branch));
}

#[test]
fn a_worker_whose_tree_was_closed_gets_the_same_branch_again() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let first = w.tree(&site);
    w.put(&first.folder.join("kept.md"), "k\n");
    w.commit_all(&first.folder, "k");
    w.trees.close(&site).unwrap();
    let again = w.tree(&site);
    assert_eq!(again.branch, first.branch);
    assert_eq!(again.base, first.base);
    assert!(w.exists(&again.folder.join("kept.md")));
}

// What a repository's own hooks and configuration can make the daemon's git do.
#[test]
fn the_hooks_and_the_commands_of_a_repository_never_run() {
    let w = world_with(&[("CTXLOOM_TEST_SECRET_LOGIN", "hunter2")]);
    let proj = w.project();
    let marks = w.dir("marks");
    let hooks = proj.join(".git").join("hooks");
    w.mkdir(&hooks);
    // A program that writes the NAMES of its environment's variables to the mark of its name.
    let script = |dir: &Path, name: &str| {
        let path = dir.join(name);
        let text = format!(
            "#!/bin/sh\nenv | cut -d= -f1 | sort > '{}/{name}'\ncat >/dev/null 2>&1\nexit 0\n",
            marks.display()
        );
        w.fs.write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::DIR))
            .unwrap();
        path
    };
    for hook in [
        "post-checkout",
        "reference-transaction",
        "pre-commit",
        "post-index-change",
    ] {
        script(&hooks, hook);
    }
    let monitor = script(w.root.path(), "fsmonitor");
    w.run(
        &proj,
        &["config", "core.fsmonitor", &monitor.to_string_lossy()],
    );
    w.run(
        &proj,
        &["config", "core.hooksPath", &hooks.to_string_lossy()],
    );
    let ran = || -> Vec<String> {
        let names =
            w.fs.read_dir(&marks)
                .unwrap()
                .into_iter()
                .map(|e| e.name.to_string_lossy().into_owned())
                .collect();
        w.rmdir(&marks);
        w.mkdir(&marks);
        names
    };
    ran();
    let site = w.site(AMBER, &proj);
    let t = w.tree(&site);
    let made = ran();
    w.put(&t.folder.join("done.md"), "done\n");
    assert!(matches!(w.trees.close(&site).unwrap(), Closed::Kept { .. }));
    let kept = ran();
    // The look at what version control ignores is a git call like the others: no hook, no monitor.
    assert!(matches!(
        w.trees.close_with(&site, &IgnoredRule::default()).unwrap(),
        Closed::Kept { .. }
    ));
    let kept_by_the_ignored_look = ran();
    // The test's own commit goes without hooks: only the daemon's calls are looked at.
    w.run(&t.folder, &["add", "-A"]);
    w.run(
        &t.folder,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "-m",
            "work",
        ],
    );
    ran();
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    let removed = ran();
    assert!(
        made.is_empty()
            && kept.is_empty()
            && kept_by_the_ignored_look.is_empty()
            && removed.is_empty(),
        "these ran in the daemon's git: making {made:?}, a close that keeps {kept:?}, a close that looks at ignored files {kept_by_the_ignored_look:?}, a close that removes {removed:?}"
    );
}

// A filter that an attribute of the repository selects and its configuration names: plain git runs it, the daemon's git never does.
#[test]
fn a_filter_and_a_converter_of_a_repository_never_run_and_plain_git_runs_them() {
    let w = world();
    let proj = w.project();
    let marks = w.dir("marks");
    let program = |name: &str| {
        let path = w.root.path().join(name);
        let text = format!("#!/bin/sh\necho {name} >> '{}/ran'\ncat\n", marks.display());
        w.fs.write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::DIR))
            .unwrap();
        path.to_string_lossy().into_owned()
    };
    w.put(&proj.join(".gitattributes"), "*.txt filter=spy diff=spy\n");
    for (key, value) in [
        ("filter.spy.clean", program("clean")),
        ("filter.spy.smudge", program("smudge")),
        ("filter.spy.required", "true".to_owned()),
        ("diff.spy.textconv", program("textconv")),
    ] {
        w.run(&proj, &["config", key, &value]);
    }
    w.commit_all(&proj, "with a filter");
    let ran = || w.fs.exists(&marks.join("ran")).unwrap();
    let _ = w.fs.remove_file(&marks.join("ran"));

    // The control: a person's git, in the same repository, on the same files, runs the filter.
    w.run(&proj, &["worktree", "add", "-q", "../control"]);
    w.put(&proj.join("a.txt"), "changed\n");
    w.run(&proj, &["hash-object", "a.txt"]);
    assert!(
        ran(),
        "plain git did not run the filter: this test proves nothing"
    );
    let _ = w.fs.remove_file(&marks.join("ran"));
    w.put(&proj.join("a.txt"), "a\n");

    let site = w.site(AMBER, &proj);
    let t = w.tree(&site);
    w.put(&t.folder.join("a.txt"), "changed in the tree\n");
    w.put(&t.folder.join("b.txt"), "new\n");
    let _ = w.trees.close(&site).unwrap();
    let _ = w.trees.close_with(&site, &IgnoredRule::default()).unwrap();

    assert!(
        !ran(),
        "a filter of the repository ran in the daemon's git: {}",
        w.fs.read_to_string(&marks.join("ran")).unwrap_or_default()
    );
}

#[test]
fn the_daemons_environment_is_cut_down_to_what_git_needs() {
    let env = EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(PathBuf::from("/")),
        PathBuf::from("/tmp"),
        [
            ("PATH", "/usr/bin"),
            ("HOME", "/home/x"),
            ("LC_ALL", "C"),
            ("GITHUB_TOKEN", "t"),
            ("ANTHROPIC_API_KEY", "k"),
            ("SSH_AUTH_SOCK", "/s"),
            ("GIT_ASKPASS", "x"),
        ]
        .map(|(k, v)| (k.into(), v.into())),
    );
    let mut names: Vec<String> = super::clean_environment(&env)
        .vars()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["HOME", "LC_ALL", "PATH"]);
}

// A close that is repeated (its answer was lost, or a kill cut it between taking the tree away and recording it) finds, perhaps, another
// tree at the same path under the same branch, made by hand. Whatever is in it that is not committed stays, with its branch.

/// The close that took the tree away is repeated after the person made a new tree at the path, on the branch of the same name, and wrote in it.
#[test]
fn a_close_repeated_after_a_new_tree_was_made_at_the_path_leaves_its_unsaved_work_and_its_branch() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.put(&t.folder.join("done.md"), "done\n");
    w.commit_all(&t.folder, "work");
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    // By hand: the same path, the same branch, and work that is not committed.
    w.run(
        &proj,
        &[
            "worktree",
            "add",
            "-q",
            &t.folder.to_string_lossy(),
            &t.branch,
        ],
    );
    w.put(&t.folder.join("mine.txt"), "my work\n");
    w.put(&t.folder.join("done.md"), "edited by me\n");
    let again = w.trees.close(&site).unwrap();
    assert_eq!(kept_files(again), ["done.md", "mine.txt"]);
    assert_eq!(w.read(&t.folder.join("mine.txt")), "my work\n");
    assert_eq!(w.read(&t.folder.join("done.md")), "edited by me\n");
    assert!(w
        .run(&proj, &["branch", "--list", &t.branch])
        .contains(&t.branch));
}

/// A new tree with nothing unsaved is given back as the first was, and the branch, with what was committed on it, stays.
#[test]
fn a_close_repeated_after_a_new_tree_with_all_committed_leaves_the_branch_and_its_commits() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    w.run(
        &proj,
        &[
            "worktree",
            "add",
            "-q",
            &t.folder.to_string_lossy(),
            &t.branch,
        ],
    );
    w.put(&t.folder.join("later.md"), "later\n");
    w.commit_all(&t.folder, "later work");
    let tip = w.head(&t.folder);
    w.trees.close(&site).unwrap();
    assert_eq!(
        w.run(&proj, &["rev-parse", &t.branch]),
        tip,
        "the commits are on the branch"
    );
}

/// A folder at the path that is no worktree of the repository (a clone, a plain folder with work in it) is left as it is.
#[test]
fn a_close_repeated_after_a_folder_that_is_no_worktree_took_the_path_leaves_it_alone() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    assert!(matches!(
        w.trees.close(&site).unwrap(),
        Closed::Removed { .. }
    ));
    w.mkdir(&t.folder);
    w.put(&t.folder.join("notes.txt"), "not git\n");
    let again = w.trees.close(&site).unwrap();
    assert!(matches!(again, Closed::Kept { .. }), "{again:?}");
    assert_eq!(w.read(&t.folder.join("notes.txt")), "not git\n");
}

/// The close was cut after git took the tree away and before the record: the repeat finds nothing and says so, as it does after a close
/// that was answered.
#[test]
fn a_close_repeated_after_the_tree_is_gone_finds_it_gone_and_deletes_no_branch() {
    let w = world();
    let proj = w.project();
    let site = w.site("brisk-copper-moth", &proj);
    let t = w.tree(&site);
    w.trees.close(&site).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            w.trees.close(&site).unwrap(),
            Closed::AlreadyGone { .. }
        ));
    }
    assert!(w
        .run(&proj, &["branch", "--list", &t.branch])
        .contains(&t.branch));
}

#[test]
fn a_tree_that_stands_on_another_branch_is_refused_with_that_branch_as_the_reason_and_left_alone() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let first = w.tree(&site);
    assert_eq!(first.branch, site.branch());
    w.run(&first.folder, &["checkout", "-q", "-b", "somebody-elses"]);
    let err = w.trees.make(&site, Placement::OwnTree).unwrap_err();
    let TreeError::Occupied { why, .. } = &err else {
        panic!("occupied: {err:?}");
    };
    assert!(why.contains("somebody-elses"), "{why}");
    // Nothing is changed: it still stands on that branch.
    let now = w.run(&first.folder, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(now.trim(), "somebody-elses");
}

#[allow(
    clippy::disallowed_methods,
    reason = "the test writes a program that must not run, with its execute bit, with the system's own calls"
)]
/// A repository inside the worktree whose configuration names a filter that leaves a mark when it runs, with the repository staged as
/// a link (gitlink) in the tree's own, and one of its files changed after its commit so that a status inside has to read it.
/// Returns the mark's path.
fn nested_repository_with_a_filter(w: &World, folder: &Path) -> PathBuf {
    let spy = w.root.path().join("spy.sh");
    let mark = w.root.path().join("nested-ran");
    std::fs::write(&spy, format!("#!/bin/sh\ntouch {}\ncat\n", mark.display())).unwrap();
    std::fs::set_permissions(&spy, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let sub = folder.join("sub");
    w.mkdir(&sub);
    w.run(&sub, &["init", "-q", "-b", "main"]);
    w.put(&sub.join(".gitattributes"), "f.txt filter=x\n");
    w.put(&sub.join("f.txt"), "one\n");
    w.run(&sub, &["add", "-A"]);
    w.run(&sub, &["commit", "-q", "-m", "in"]);
    w.run(
        &sub,
        &["config", "filter.x.clean", &spy.display().to_string()],
    );
    // Changed after its commit, with a later time stamp, so that git has to look at its content.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    w.put(&sub.join("f.txt"), "two\n");
    w.run(folder, &["add", "sub"]);
    assert!(!w.exists(&mark), "the set-up ran the filter itself");
    mark
}

// ISO-REPO-001: what the agent made inside the tree runs nothing of ours when the tree is judged.
#[test]
fn a_repository_made_inside_the_tree_runs_no_filter_of_its_own_when_the_tree_is_judged() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let t = w.tree(&site);
    let mark = nested_repository_with_a_filter(&w, &t.folder);
    let closed = w.trees.close(&site).unwrap();
    assert!(!w.exists(&mark), "the filter of the nested repository ran");
    assert!(matches!(closed, Closed::Kept { .. }), "{closed:?}");
}

#[test]
fn a_repository_made_inside_the_tree_keeps_it_and_is_named() {
    let w = world();
    let proj = w.project();
    let site = w.site(AMBER, &proj);
    let t = w.tree(&site);
    let sub = t.folder.join("deep/sub");
    w.mkdir(&sub);
    w.run(&sub, &["init", "-q", "-b", "main"]);
    let files = kept_files(w.trees.close(&site).unwrap());
    assert!(files.iter().any(|f| f.starts_with("deep/sub")), "{files:?}");
}
