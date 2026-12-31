//! Real git in temporary repositories, a temporary HOME and no user configuration.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_ports::Mount;
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite};

use super::{Ended, OneOffTree};

struct World {
    root: TestDir,
    git: Runner,
    fs: Arc<dyn Fs>,
    trees: worker_tree::GitWorkerTrees,
}

fn world() -> World {
    let root = TestDir::new("one-off-tree");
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
        ("HOME".into(), home.into_os_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_SYSTEM".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_TEMPLATE_DIR".into(), templates.into_os_string()),
        ("GIT_AUTHOR_NAME".into(), "t".into()),
        ("GIT_AUTHOR_EMAIL".into(), "t@example.invalid".into()),
        ("GIT_COMMITTER_NAME".into(), "t".into()),
        ("GIT_COMMITTER_EMAIL".into(), "t@example.invalid".into()),
    ];
    let env = Arc::new(EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(root.path().to_path_buf()),
        root.path().to_path_buf(),
        vars,
    ));
    let git = Runner::new("git", Duration::from_secs(30), env);
    let trees = worker_tree::GitWorkerTrees::new(git.clone(), fs.clone());
    World {
        root,
        git,
        fs,
        trees,
    }
}

impl World {
    fn run(&self, dir: &Path, args: &[&str]) -> String {
        match self.git.run(&Invocation::new(Some(dir), args)) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} in {}: {e:?}", dir.display()),
        }
    }

    fn put(&self, path: &Path, text: &str) {
        self.fs
            .create_dir_all(path.parent().unwrap(), Mode::DIR)
            .unwrap();
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::FILE))
            .unwrap();
    }

    fn exists(&self, path: &Path) -> bool {
        self.fs.exists(path).unwrap()
    }

    /// A repository "proj" with one commit holding "a.txt" and a `.claude` directory.
    fn project(&self) -> PathBuf {
        let p = self.root.path().join("proj");
        self.fs.create_dir_all(&p, Mode::DIR).unwrap();
        self.run(&p, &["init", "-q", "-b", "main"]);
        self.put(&p.join("a.txt"), "a\n");
        self.put(&p.join(".claude/settings.json"), "{}\n");
        self.run(&p, &["add", "."]);
        self.run(&p, &["commit", "-q", "-m", "first"]);
        p
    }

    fn site(&self, project: &Path) -> WorkerSite {
        WorkerSite {
            worker: "swift-otter".to_owned(),
            orchestrator_dir: project.to_path_buf(),
            trees_dir: self.root.path().join("data").join("trees"),
        }
    }

    fn make(&self, project: &Path) -> OneOffTree {
        OneOffTree::make(&self.trees, &self.fs, &self.site(project))
            .expect("a tree for the request")
    }
}

fn mount_of<'a>(mounts: &'a [Mount], inside: &Path) -> &'a Mount {
    mounts
        .iter()
        .find(|m| m.inside == inside)
        .unwrap_or_else(|| panic!("no mount at {}: {mounts:#?}", inside.display()))
}

#[test]
fn the_request_works_in_a_tree_from_the_last_commit_and_the_start_says_which_and_what_is_left_out()
{
    let w = world();
    let project = w.project();
    w.put(&project.join("new.txt"), "not committed\n");
    w.put(&project.join("a.txt"), "changed\n");
    let tree = w.make(&project);
    assert!(tree
        .work_dir()
        .starts_with(w.root.path().join("data/trees")));
    assert_eq!(
        w.run(tree.work_dir(), &["branch", "--show-current"]),
        "ctxloom/swift-otter"
    );
    // What was not committed is not in it.
    assert_eq!(
        w.fs.read_to_string(&tree.work_dir().join("a.txt")).unwrap(),
        "a\n"
    );
    assert!(!w.exists(&tree.work_dir().join("new.txt")));
    let lines = tree.lines();
    assert!(
        lines[0].starts_with("worktree: branch ctxloom/swift-otter, from commit "),
        "{lines:?}"
    );
    let head = w.run(&project, &["rev-parse", "--short=8", "HEAD"]);
    assert!(lines[0].ends_with(&head), "{lines:?}");
    assert_eq!(lines[1], "not included: 2 files that are not committed");
}

#[test]
fn nothing_is_said_of_left_out_files_when_everything_is_committed() {
    let w = world();
    let project = w.project();
    let lines = w.make(&project).lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
}

#[test]
fn the_box_has_its_tree_writable_and_version_control_read_only_but_where_commits_go() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let mounts = tree.mounts();
    let folder = tree.work_dir().to_path_buf();
    let common = w.fs.canonicalize(&project.join(".git")).unwrap();
    let own = common.join("worktrees/swift-otter");
    // The same path inside as outside, everywhere.
    assert!(mounts.iter().all(|m| m.outside == m.inside), "{mounts:#?}");
    assert!(mount_of(&mounts, &folder).write);
    assert!(!mount_of(&mounts, &common).write);
    for part in ["objects", "refs", "logs"] {
        assert!(mount_of(&mounts, &common.join(part)).write, "{part}");
    }
    assert!(mount_of(&mounts, &own).write);
    for closed in ["commondir", "gitdir", "config.worktree", "modules"] {
        assert!(!mount_of(&mounts, &own.join(closed)).write, "{closed}");
    }
    assert!(!mount_of(&mounts, &folder.join(".git")).write);
    // A parent is mounted before what lies in it: a later mount lies over an earlier one.
    let at = |p: &Path| mounts.iter().position(|m| m.inside == p).unwrap();
    assert!(at(&folder) < at(&folder.join(".git")));
    assert!(at(&common) < at(&common.join("objects")));
    assert!(at(&own) < at(&own.join("gitdir")));
    // Its own index and HEAD are in the directory that is writable, and the configuration and hooks are not.
    assert!(w.exists(&own.join("HEAD")));
    assert!(mounts.iter().all(|m| m.inside != common.join("config")));
}

#[test]
fn what_the_assistants_and_ctxloom_keep_is_read_only_and_a_missing_one_has_an_empty_stand_in_that_version_control_does_not_see(
) {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let mounts = tree.mounts();
    let folder = tree.work_dir().to_path_buf();
    // One that the commit has: onto itself, read-only.
    assert!(!mount_of(&mounts, &folder.join(".claude")).write);
    // Those that it has not: a stand-in, empty, read-only.
    for name in [
        ".ctxloom",
        ".mcp.json",
        "opencode.json",
        "opencode.jsonc",
        "tui.json",
        "tui.jsonc",
        ".opencode",
    ] {
        let at = folder.join(name);
        assert!(!mount_of(&mounts, &at).write, "{name}");
        assert!(w.exists(&at), "the stand-in of {name}");
    }
    assert_eq!(w.fs.read_to_string(&folder.join(".mcp.json")).unwrap(), "");
    assert!(
        w.exists(&folder.join(".opencode/.gitignore")),
        "opencode does not start in a read-only .opencode without it"
    );
    // `git add -A` inside would take a stand-in; the start keeps them out of version control.
    w.run(&folder, &["add", "-A"]);
    assert_eq!(w.run(&folder, &["status", "--porcelain"]), "");
    // The person's repository has no change of its own for it.
    assert_eq!(w.run(&project, &["status", "--porcelain"]), "");
}

#[test]
fn a_project_with_no_version_control_or_no_commit_is_refused_with_the_commands_that_make_them() {
    let w = world();
    let bare = w.root.path().join("plain");
    w.fs.create_dir_all(&bare, Mode::DIR).unwrap();
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.site(&bare))
        .err()
        .expect("refused");
    assert!(
        refused.contains("git init") && refused.contains("git commit"),
        "{refused}"
    );
    let empty = w.root.path().join("empty");
    w.fs.create_dir_all(&empty, Mode::DIR).unwrap();
    w.run(&empty, &["init", "-q", "-b", "main"]);
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.site(&empty))
        .err()
        .expect("refused");
    assert!(refused.contains("git commit"), "{refused}");
    assert!(!refused.contains("git init"), "{refused}");
}

fn end(w: &World, tree: OneOffTree) -> Ended {
    tree.end(&w.trees, &w.fs, &w.git, &IgnoredRule::default())
}

#[test]
fn a_tree_in_which_nothing_changed_goes_with_its_branch_and_its_stand_ins() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    assert!(
        w.exists(&folder.join("a.txt")),
        "there is a tree to take back"
    );
    assert!(w.exists(&folder.join(".mcp.json")), "and a stand-in");
    let ended = end(&w, tree);
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
    assert!(!w.exists(&folder));
    assert_eq!(
        w.run(&project, &["branch", "--list", "ctxloom/swift-otter"]),
        ""
    );
    assert_eq!(
        w.run(&project, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    // What the start put into the person's repository for the stand-ins is gone too.
    let exclude =
        w.fs.read_to_string(&project.join(".git/info/exclude"))
            .unwrap_or_default();
    assert!(!exclude.contains(".mcp.json"), "{exclude}");
    assert_eq!(w.run(&project, &["status", "--porcelain"]), "");
}

#[test]
fn a_tree_with_a_commit_stays_with_its_branch_and_is_named_with_the_number_of_commits() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    w.put(&folder.join("b.txt"), "b\n");
    w.run(&folder, &["add", "b.txt"]);
    w.run(&folder, &["commit", "-q", "-m", "second"]);
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("kept: {ended:?}")
    };
    assert_eq!(
        line,
        &format!(
            "kept: branch ctxloom/swift-otter in {}, 1 commit",
            w.root.path().join("data/trees/swift-otter").display()
        )
    );
    assert!(w.exists(&folder.join("b.txt")));
    // The stand-ins are gone, so that what stays is the person's to merge and holds nothing of ctxloom's.
    assert!(!w.exists(&folder.join(".mcp.json")));
    assert_eq!(w.run(&folder, &["status", "--porcelain"]), "");
    assert!(w
        .run(&project, &["branch", "--list", "ctxloom/swift-otter"])
        .ends_with("ctxloom/swift-otter"));
}

#[test]
fn a_tree_with_an_uncommitted_change_stays_and_says_so() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    w.put(&folder.join("a.txt"), "edited\n");
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("kept: {ended:?}")
    };
    assert_eq!(
        line,
        &format!(
            "kept: branch ctxloom/swift-otter in {}, no commit, 1 file not committed",
            w.root.path().join("data/trees/swift-otter").display()
        )
    );
    assert!(w.exists(&folder.join("a.txt")));
}
