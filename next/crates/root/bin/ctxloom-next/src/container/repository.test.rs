//! The box's own repository, over real git in temporary projects, a temporary HOME and no user configuration. What is asked of it is
//! what the box has: git run as the box runs it (the repository as the git directory, the tree as its worktree), and the project as it
//! was.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant files and read directories as the box could, with the system's own calls"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::WorkerSite;

use super::{boxes_dir, BoxRepository};
use crate::container::tree::OneOffTree;

struct World {
    root: TestDir,
    git: Runner,
    fs: Arc<dyn Fs>,
    trees: worker_tree::GitWorkerTrees,
}

fn world() -> World {
    let root = TestDir::new("box-repository");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let home = root.path().join("home");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    let process = EnvSnapshot::from_process();
    let path = process.var("PATH").unwrap_or_default().to_os_string();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.into_os_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_SYSTEM".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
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

    /// Git as the box runs it: the repository is the git directory, the tree is its worktree.
    fn inside(&self, tree: &OneOffTree, args: &[&str]) -> String {
        let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
            ("GIT_DIR".into(), tree.repository().path().into_os_string()),
            ("GIT_WORK_TREE".into(), tree.folder().as_os_str().to_owned()),
        ];
        let invocation = Invocation {
            extra_env: &extra,
            ..Invocation::new(Some(tree.folder()), args)
        };
        match self.git.run(&invocation) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} inside: {e:?}"),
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

    /// A project with two commits, a branch, a tag, an annotated tag and a stash entry of the person's.
    fn project(&self, extra: &[&str]) -> PathBuf {
        let p = self.root.path().join("proj");
        self.fs.create_dir_all(&p, Mode::DIR).unwrap();
        let mut init = vec!["init", "-q", "-b", "main"];
        init.extend(extra);
        self.run(&p, &init);
        self.run(&p, &["config", "user.name", "Ada Lovelace"]);
        self.run(&p, &["config", "user.email", "ada@example.invalid"]);
        self.put(&p.join("a.txt"), "a\n");
        self.run(&p, &["add", "."]);
        self.run(&p, &["commit", "-q", "-m", "first"]);
        self.run(&p, &["branch", "old"]);
        self.run(&p, &["tag", "light"]);
        self.run(&p, &["tag", "-a", "-m", "annotated", "heavy"]);
        self.put(&p.join("b.txt"), "b\n");
        self.run(&p, &["add", "."]);
        self.run(&p, &["commit", "-q", "-m", "second"]);
        self.put(&p.join("b.txt"), "changed\n");
        self.run(&p, &["stash", "-q"]);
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
        OneOffTree::make(&self.trees, &self.fs, &self.git, &self.site(project))
            .expect("a tree for the request")
    }
}

/// The tree's repository has the project's branches and tags under their own names, starts on the request's branch, borrows the
/// project's objects and does not list the person's stash; a tag that has a note is still one.
#[test]
fn the_repository_has_the_projects_branches_and_tags_under_their_names_and_borrows_its_objects() {
    let w = world();
    let project = w.project(&[]);
    let tree = w.make(&project);
    let refs = w.inside(&tree, &["for-each-ref", "--format=%(refname)"]);
    for name in [
        "refs/heads/main",
        "refs/heads/old",
        "refs/heads/ctxloom/swift-otter",
        "refs/tags/light",
        "refs/tags/heavy",
    ] {
        assert!(refs.lines().any(|l| l == name), "{name} in {refs}");
    }
    assert!(
        !refs.contains("stash"),
        "the person's stash is not listed: {refs}"
    );
    assert!(!refs.contains("ctxloom/in"), "ours is not listed: {refs}");
    assert_eq!(
        w.inside(&tree, &["symbolic-ref", "HEAD"]),
        "refs/heads/ctxloom/swift-otter"
    );
    // A tag with a note is a tag that names a commit.
    assert_eq!(
        w.inside(&tree, &["rev-parse", "heavy^{commit}"]),
        w.run(&project, &["rev-parse", "heavy^{commit}"])
    );
    assert_eq!(
        w.inside(&tree, &["log", "--format=%s", "main"]),
        "second\nfirst"
    );
    // It holds no history of its own: the objects are the project's.
    let alternates =
        w.fs.read_to_string(&tree.repository().path().join("objects/info/alternates"))
            .unwrap();
    assert_eq!(
        alternates.trim(),
        w.fs.canonicalize(&project.join(".git/objects"))
            .unwrap()
            .display()
            .to_string()
    );
    assert_eq!(
        w.inside(&tree, &["count-objects"]),
        "0 objects, 0 kilobytes"
    );
    // The project's stash is not listed, but the object can be read as before.
    assert_eq!(w.inside(&tree, &["fsck", "--no-dangling"]), "");
}

/// The worktree's index is copied, so that the first look at what changed is clean and does not read every file; a commit inside goes
/// into the box's repository and nowhere in the project.
#[test]
fn the_index_is_copied_and_a_commit_inside_is_in_the_repository_and_not_in_the_project() {
    let w = world();
    let project = w.project(&[]);
    let tree = w.make(&project);
    assert_eq!(
        w.fs.read(&tree.repository().path().join("index")).unwrap(),
        w.fs.read(
            &w.fs
                .canonicalize(&project.join(".git"))
                .unwrap()
                .join("worktrees/swift-otter/index")
        )
        .unwrap()
    );
    assert_eq!(w.inside(&tree, &["status", "--porcelain"]), "");
    w.put(&tree.folder().join("c.txt"), "c\n");
    w.inside(&tree, &["add", "c.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "inside"]);
    assert_eq!(
        w.inside(&tree, &["log", "-1", "--format=%s", "ctxloom/swift-otter"]),
        "inside"
    );
    // The project has the branch where it was made, and no object of the commit.
    assert_eq!(
        w.run(
            &project,
            &["log", "-1", "--format=%s", "ctxloom/swift-otter"]
        ),
        "second"
    );
    let commit = w.inside(&tree, &["rev-parse", "ctxloom/swift-otter"]);
    assert!(w
        .git
        .run(&Invocation::new(
            Some(&project),
            &["cat-file", "-e", &commit]
        ))
        .is_err());
    assert_eq!(w.inside(&tree, &["fsck", "--no-dangling"]), "");
}

/// The box's configuration takes the project's by an include that comes last, names the project's hooks, the person's name and
/// e-mail address, and the project as a remote; the project's own file is not written.
#[test]
fn the_configuration_takes_the_projects_hooks_name_and_remote_and_the_projects_own_file_is_not_written(
) {
    let w = world();
    let project = w.project(&[]);
    w.run(&project, &["config", "demo.key", "from-the-project"]);
    let before = w.fs.read(&project.join(".git/config")).unwrap();
    let tree = w.make(&project);
    assert_eq!(w.inside(&tree, &["config", "demo.key"]), "from-the-project");
    assert_eq!(w.inside(&tree, &["config", "user.name"]), "Ada Lovelace");
    assert_eq!(
        w.inside(&tree, &["config", "user.email"]),
        "ada@example.invalid"
    );
    let common = w.fs.canonicalize(&project.join(".git")).unwrap();
    assert_eq!(
        w.inside(&tree, &["config", "core.hooksPath"]),
        common.join("hooks").display().to_string()
    );
    assert_eq!(
        w.inside(&tree, &["config", "remote.project.url"]),
        common.display().to_string()
    );
    assert_eq!(w.fs.read(&project.join(".git/config")).unwrap(), before);
    // A hook of the project runs at a commit inside.
    w.put(
        &common.join("hooks/pre-commit"),
        "#!/bin/sh\ntouch \"$GIT_WORK_TREE/hook-ran\"\n",
    );
    std::process::Command::new("chmod")
        .args(["+x"])
        .arg(common.join("hooks/pre-commit"))
        .status()
        .unwrap();
    w.put(&tree.folder().join("d.txt"), "d\n");
    w.inside(&tree, &["add", "d.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "hooked"]);
    assert!(tree.folder().join("hook-ran").exists());
}

/// What keeps the stand-ins out of a commit is the repository's own file of what to leave out, with the person's lists, and no variable.
#[test]
fn the_stand_ins_and_the_persons_lists_are_kept_out_by_the_repositorys_own_file() {
    let w = world();
    let project = w.project(&[]);
    w.put(&project.join(".git/info/exclude"), "*.mine\n");
    let tree = w.make(&project);
    w.put(&tree.folder().join("x.mine"), "x\n");
    w.inside(&tree, &["add", "-A"]);
    assert_eq!(w.inside(&tree, &["status", "--porcelain"]), "");
    let text =
        w.fs.read_to_string(&tree.repository().path().join("info/exclude"))
            .unwrap();
    assert!(
        text.contains("*.mine") && text.contains("/.mcp.json"),
        "{text}"
    );
}

/// A shallow project's list comes along, and git inside reads the history as far as there is one.
#[test]
fn a_shallow_projects_list_of_shallow_commits_is_copied() {
    let w = world();
    let whole = w.project(&[]);
    let project = w.root.path().join("shallow-proj");
    w.run(
        w.root.path(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &format!("file://{}", whole.display()),
            project.to_str().unwrap(),
        ],
    );
    let tree = w.make(&project);
    assert_eq!(
        w.fs.read(&tree.repository().path().join("shallow"))
            .unwrap(),
        w.fs.read(&project.join(".git/shallow")).unwrap()
    );
    assert_eq!(w.inside(&tree, &["log", "--format=%s"]), "second");
}

/// A project with SHA-256 names gets a repository with SHA-256 names, and one with its references in reftables gets one that works.
#[test]
fn a_project_with_sha256_or_with_reftables_gets_a_repository_that_works() {
    let w = world();
    let project = w.project(&["--object-format=sha256"]);
    let tree = w.make(&project);
    assert_eq!(
        w.inside(&tree, &["rev-parse", "--show-object-format"]),
        "sha256"
    );
    w.put(&tree.folder().join("c.txt"), "c\n");
    w.inside(&tree, &["add", "c.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "inside"]);
    assert_eq!(w.inside(&tree, &["log", "-1", "--format=%s"]), "inside");
    assert_eq!(w.inside(&tree, &["fsck", "--no-dangling"]), "");

    let other = world();
    let project = other.project(&["--ref-format=reftable"]);
    let tree = other.make(&project);
    assert_eq!(
        other.inside(&tree, &["log", "--format=%s", "main"]),
        "second\nfirst"
    );
    other.put(&tree.folder().join("c.txt"), "c\n");
    other.inside(&tree, &["add", "c.txt"]);
    other.inside(&tree, &["commit", "-q", "-m", "inside"]);
    assert_eq!(other.inside(&tree, &["log", "-1", "--format=%s"]), "inside");
}

/// A project that borrows its objects from another repository has that one mounted too, read-only; one that borrows from a place
/// that cannot be reached is refused, and nothing of the repository stays.
#[test]
fn a_project_that_borrows_its_objects_has_them_mounted_too_and_one_that_cannot_is_refused() {
    let w = world();
    let whole = w.project(&[]);
    let project = w.root.path().join("borrowing");
    w.run(
        w.root.path(),
        &[
            "clone",
            "-q",
            "--shared",
            whole.to_str().unwrap(),
            project.to_str().unwrap(),
        ],
    );
    let tree = w.make(&project);
    let lent = w.fs.canonicalize(&whole.join(".git/objects")).unwrap();
    let mounts = tree.mounts();
    let found = mounts
        .iter()
        .find(|m| m.inside == lent)
        .unwrap_or_else(|| panic!("the lent objects are not mounted: {mounts:#?}"));
    assert!(!found.write);
    assert_eq!(w.inside(&tree, &["log", "-1", "--format=%s"]), "second");

    // Another project, whose borrowed place is gone.
    let gone = w.root.path().join("gone-proj");
    w.run(
        w.root.path(),
        &[
            "clone",
            "-q",
            "--shared",
            whole.to_str().unwrap(),
            gone.to_str().unwrap(),
        ],
    );
    let alternates = gone.join(".git/objects/info/alternates");
    let mut listed = w.fs.read_to_string(&alternates).unwrap();
    listed.push_str("/nowhere/at/all/objects\n");
    w.fs.write_atomic(&alternates, listed.as_bytes(), Perms::Exact(Mode::FILE))
        .unwrap();
    let site = WorkerSite {
        worker: "calm-heron".to_owned(),
        ..w.site(&gone)
    };
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.git, &site)
        .err()
        .expect("refused");
    assert!(refused.contains("/nowhere/at/all/objects"), "{refused}");
    assert!(
        !boxes_dir(&site.trees_dir).join("calm-heron").exists(),
        "nothing of the repository stays"
    );
}

/// A name under which an earlier request left a repository is not taken again, and a repository is never made over one that is there.
#[test]
fn a_repository_that_an_earlier_request_left_is_not_made_over_and_its_name_is_not_taken() {
    let w = world();
    let project = w.project(&[]);
    let site = w.site(&project);
    w.fs.create_dir_all(&boxes_dir(&site.trees_dir).join(&site.worker), Mode::DIR)
        .unwrap();
    let again = crate::container::tree::free_site(&w.fs, &w.git, &site).unwrap();
    assert!(
        !boxes_dir(&site.trees_dir).join(&again.worker).exists(),
        "{}",
        again.worker
    );
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.git, &site)
        .err()
        .expect("refused");
    assert!(refused.contains("is there already"), "{refused}");
    let _ = BoxRepository::named(&site, PathBuf::new());
}

/// A ref of ours names the commit that the repository started from: what is brought in later goes against it, and `git gc` outside
/// does not take what the box borrows.
#[test]
fn a_ref_of_ours_names_the_commit_the_repository_started_from() {
    let w = world();
    let project = w.project(&[]);
    let tree = w.make(&project);
    assert_eq!(
        w.run(&project, &["rev-parse", "refs/ctxloom/in/swift-otter"]),
        w.run(&project, &["rev-parse", "ctxloom/swift-otter"])
    );
    assert!(tree.repository().dir().ends_with("data/boxes/swift-otter"));
}
