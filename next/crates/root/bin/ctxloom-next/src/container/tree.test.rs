//! Real git in temporary repositories, a temporary HOME and no user configuration.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant links, files and directories as the box could, with the system's own calls, which the file-system seam would follow or refuse"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_ports::Mount;
use file_system::{Fs, Kind, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite};

use super::{free_site, Ended, OneOffTree};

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

    /// Git as the box has it: in the box's own repository, with the tree as its worktree.
    fn run_inside(&self, tree: &OneOffTree, dir: &Path, args: &[&str]) -> String {
        let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
            ("GIT_DIR".into(), tree.repository().path().into_os_string()),
            ("GIT_WORK_TREE".into(), tree.folder().as_os_str().to_owned()),
        ];
        let invocation = Invocation {
            extra_env: &extra,
            ..Invocation::new(Some(dir), args)
        };
        match self.git.run(&invocation) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} in {}: {e:?}", dir.display()),
        }
    }

    /// Every file in version control's directory of `project` but what a commit and a worktree add, with its bytes.
    fn closed_part(&self, project: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(fs: &Arc<dyn Fs>, dir: &Path, root: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let mut entries = fs.read_dir(dir).unwrap();
            entries.sort_by_key(|e| e.name.clone());
            for e in entries {
                let path = dir.join(&e.name);
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                let first = rel.components().next().unwrap().as_os_str().to_owned();
                if ["objects", "refs", "logs", "worktrees", "index", "ORIG_HEAD"]
                    .iter()
                    .any(|n| first == *n)
                {
                    continue;
                }
                if e.kind == Kind::Dir {
                    walk(fs, &path, root, out);
                } else {
                    out.push((rel, fs.read(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        let git = project.join(".git");
        walk(&self.fs, &git, &git, &mut out);
        out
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
        OneOffTree::make(&self.trees, &self.fs, &self.git, &self.site(project))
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
fn the_box_has_its_tree_writable_the_project_s_version_control_read_only_as_a_whole_and_a_repository_of_its_own(
) {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let mounts = tree.mounts();
    let folder = tree.work_dir().to_path_buf();
    let common = w.fs.canonicalize(&project.join(".git")).unwrap();
    let repository = tree.repository();
    // The same path inside as outside, but for the file that names the repository.
    assert!(
        mounts
            .iter()
            .all(|m| m.outside == m.inside || m.inside == folder.join(".git")),
        "{mounts:#?}"
    );
    assert!(mount_of(&mounts, &folder).write);
    // All of the project's version control is read-only: nothing lies in it that is writable, and nothing of the worktree's own.
    assert!(!mount_of(&mounts, &common).write);
    assert!(
        mounts
            .iter()
            .filter(|m| m.write)
            .all(|m| !m.inside.starts_with(&common)),
        "{mounts:#?}"
    );
    // The repository is writable; the file that names it lies over the tree's own `.git`, read-only.
    assert!(mount_of(&mounts, &repository.path()).write);
    let over = mount_of(&mounts, &folder.join(".git"));
    assert_eq!(over.outside, repository.gitfile());
    assert!(!over.write);
    assert_eq!(
        w.fs.read_to_string(&repository.gitfile()).unwrap(),
        format!("gitdir: {}\n", repository.path().display())
    );
    // A parent is mounted before what lies in it: a later mount lies over an earlier one.
    let at = |p: &Path| mounts.iter().position(|m| m.inside == p).unwrap();
    assert!(at(&folder) < at(&folder.join(".git")));
    // The repository does not lie in the tree or in the project.
    assert!(!repository.path().starts_with(&folder));
    assert!(!repository.path().starts_with(&project));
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
    w.run_inside(&tree, &folder, &["add", "-A"]);
    assert_eq!(w.run_inside(&tree, &folder, &["status", "--porcelain"]), "");
    // The person's repository has no change of its own for it.
    assert_eq!(w.run(&project, &["status", "--porcelain"]), "");
}

#[test]
fn a_project_with_no_version_control_or_no_commit_is_refused_with_the_commands_that_make_them() {
    let w = world();
    let bare = w.root.path().join("plain");
    w.fs.create_dir_all(&bare, Mode::DIR).unwrap();
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.git, &w.site(&bare))
        .err()
        .expect("refused");
    assert!(
        refused.contains("git init") && refused.contains("git commit"),
        "{refused}"
    );
    let empty = w.root.path().join("empty");
    w.fs.create_dir_all(&empty, Mode::DIR).unwrap();
    w.run(&empty, &["init", "-q", "-b", "main"]);
    let refused = OneOffTree::make(&w.trees, &w.fs, &w.git, &w.site(&empty))
        .err()
        .expect("refused");
    assert!(refused.contains("git commit"), "{refused}");
    assert!(!refused.contains("git init"), "{refused}");
}

fn end(w: &World, tree: OneOffTree) -> Ended {
    tree.end(&w.trees, &w.fs, &w.git, &IgnoredRule::default(), None)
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
    // The person's repository has no change.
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

#[test]
fn the_project_s_version_control_directory_is_the_same_while_the_box_works_and_commits() {
    let w = world();
    let project = w.project();
    // The person's own file of what to leave out, which every tree of the repository shares.
    w.fs.create_dir_all(&project.join(".git/info"), Mode::DIR)
        .unwrap();
    w.put(&project.join(".git/info/exclude"), "# mine\n*.mine\n");
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    let common = project.join(".git");
    let everything = |w: &World| -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut pending = vec![common.clone()];
        while let Some(dir) = pending.pop() {
            for e in w.fs.read_dir(&dir).unwrap() {
                let path = dir.join(&e.name);
                if e.kind == Kind::Dir {
                    pending.push(path);
                } else {
                    out.push((path.clone(), w.fs.read(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    };
    let before = everything(&w);
    // Inside, the stand-ins are kept out by the repository's own file; the person's own file is not written.
    w.run_inside(&tree, &folder, &["add", "-A"]);
    assert_eq!(w.run_inside(&tree, &folder, &["status", "--porcelain"]), "");
    w.put(&folder.join("b.txt"), "b\n");
    w.run_inside(&tree, &folder, &["add", "-A"]);
    w.run_inside(&tree, &folder, &["commit", "-q", "-m", "second"]);
    assert_eq!(everything(&w), before, "not a byte of it changed");
    assert_eq!(w.run(&project, &["status", "--porcelain"]), "");
}

#[test]
fn what_the_project_s_configuration_names_to_leave_out_is_left_out_inside_too() {
    let w = world();
    let project = w.project();
    w.put(&project.join("../ignore-me"), "*.tmp\n");
    w.run(&project, &["config", "core.excludesFile", "../ignore-me"]);
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    w.put(&folder.join("x.tmp"), "x\n");
    w.run_inside(&tree, &folder, &["add", "-A"]);
    assert_eq!(w.run_inside(&tree, &folder, &["status", "--porcelain"]), "");
    assert!(!w
        .run_inside(&tree, &folder, &["ls-files"])
        .contains("x.tmp"));
}

#[test]
fn two_requests_at_once_each_keep_their_own_stand_ins_out_and_the_end_of_one_leaves_the_other() {
    let w = world();
    let project = w.project();
    let before = w.closed_part(&project);
    let one = w.make(&project);
    let second_site = WorkerSite {
        worker: "calm-heron".to_owned(),
        ..w.site(&project)
    };
    let two = OneOffTree::make(&w.trees, &w.fs, &w.git, &second_site).expect("a second tree");
    for tree in [&one, &two] {
        let folder = tree.work_dir().to_path_buf();
        w.run_inside(tree, &folder, &["add", "-A"]);
        assert_eq!(w.run_inside(tree, &folder, &["status", "--porcelain"]), "");
    }
    let folder_two = two.work_dir().to_path_buf();
    assert!(matches!(end(&w, one), Ended::Gone));
    w.run_inside(&two, &folder_two, &["add", "-A"]);
    assert_eq!(
        w.run_inside(&two, &folder_two, &["status", "--porcelain"]),
        ""
    );
    assert!(matches!(end(&w, two), Ended::Gone));
    assert_eq!(w.closed_part(&project), before);
}

#[test]
fn the_request_s_tree_and_branch_have_a_short_readable_name_that_is_not_the_session_s_id_and_one_in_use_is_not_taken(
) {
    let w = world();
    let project = w.project();
    let mut site = w.site(&project);
    site.worker = "s_01J9Z7K3-4".to_owned();
    let first = free_site(&w.fs, &w.git, &site).unwrap();
    assert_ne!(first.worker, site.worker, "the id stays with ctxloom");
    assert!(
        first.worker.contains('-') && !first.worker.contains('_'),
        "{}",
        first.worker
    );
    // The same request gets the same name; a folder in use makes the next one.
    assert_eq!(
        free_site(&w.fs, &w.git, &site).unwrap().worker,
        first.worker
    );
    w.fs.create_dir_all(&first.folder(), Mode::DIR).unwrap();
    let second = free_site(&w.fs, &w.git, &site).unwrap();
    assert_ne!(second.worker, first.worker);
    // A branch in use does the same.
    w.run(&project, &["branch", &second.branch()]);
    let third = free_site(&w.fs, &w.git, &site).unwrap();
    assert!(![&first.worker, &second.worker].contains(&&third.worker));
    let tree = OneOffTree::make(&w.trees, &w.fs, &w.git, &third).unwrap();
    assert_eq!(
        w.run(tree.work_dir(), &["branch", "--show-current"]),
        format!("ctxloom/{}", third.worker)
    );
}

fn common_of(w: &World, project: &Path) -> PathBuf {
    w.fs.canonicalize(&project.join(".git")).unwrap()
}

#[test]
fn a_link_that_the_box_put_in_the_logs_does_not_reach_a_file_of_the_person_when_the_tree_is_ended()
{
    use std::os::unix::fs::symlink;
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    // The box replaces the directory of the branch's reflog by a link to a directory of the person's, where a file has the branch's name.
    let victim = w.root.path().join("persons-notes");
    w.put(&victim.join("swift-otter"), "keep me\n");
    let logs = common_of(&w, &project).join("logs/refs/heads/ctxloom");
    std::fs::create_dir_all(logs.parent().unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&logs);
    symlink(&victim, &logs).unwrap();
    let ended = end(&w, tree);
    assert_eq!(
        std::fs::read_to_string(victim.join("swift-otter")).unwrap(),
        "keep me\n",
        "{ended:?}"
    );
    let Ended::Kept { line, .. } = &ended else {
        panic!("a link in the logs is named: {ended:?}")
    };
    assert!(line.contains("logs/refs/heads/ctxloom"), "{line}");
    // The link itself is taken away, so that nobody else's command follows it.
    assert!(std::fs::symlink_metadata(&logs).is_err());
    assert!(w.exists(&folder));
}

#[test]
fn a_ref_that_is_a_link_or_a_directory_is_named_and_nothing_is_judged_on_it() {
    use std::os::unix::fs::symlink;
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let target = w.root.path().join("a-file-of-the-person");
    w.put(&target, "0000\n");
    let common = common_of(&w, &project);
    let branch = common.join("refs/heads/ctxloom/swift-otter");
    w.fs.remove_file(&branch).unwrap();
    symlink(&target, &branch).unwrap();
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(line.contains("refs/heads/ctxloom/swift-otter"), "{line}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "0000\n");
}

#[test]
fn a_directory_where_the_branch_s_ref_belongs_keeps_the_tree_and_is_named() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let branch = common_of(&w, &project).join("refs/heads/ctxloom/swift-otter");
    w.fs.remove_file(&branch).unwrap();
    w.fs.create_dir_all(&branch, Mode::DIR).unwrap();
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(line.contains("refs/heads/ctxloom/swift-otter"), "{line}");
}

#[test]
fn a_link_in_the_worktrees_own_directory_is_named_too() {
    use std::os::unix::fs::symlink;
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let own = common_of(&w, &project).join("worktrees/swift-otter");
    let target = w.root.path().join("persons-head");
    w.put(&target, "ref: refs/heads/main\n");
    let _ = std::fs::remove_file(own.join("ORIG_HEAD"));
    symlink(&target, own.join("ORIG_HEAD")).unwrap();
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(line.contains("ORIG_HEAD"), "{line}");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "ref: refs/heads/main\n"
    );
}

#[test]
fn an_operation_left_half_done_keeps_the_tree_and_a_command_in_its_list_is_named() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let own = common_of(&w, &project).join("worktrees/swift-otter");
    let todo = own.join("rebase-merge/git-rebase-todo");
    let mark = w.root.path().join("exec-ran");
    w.put(
        &todo,
        &format!("pick 1234567 first\nexec touch {}\n", mark.display()),
    );
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(line.contains("rebase"), "{line}");
    assert!(line.contains("exec touch"), "{line}");
    assert!(!w.exists(&mark));
}

#[test]
fn a_rebase_with_nothing_to_run_in_its_list_is_still_kept_but_not_accused() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let own = common_of(&w, &project).join("worktrees/swift-otter");
    w.put(
        &own.join("rebase-merge/git-rebase-todo"),
        "pick 1234567 first\n",
    );
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(line.contains("rebase"), "{line}");
    assert!(!line.contains("exec"), "{line}");
}

#[test]
fn a_project_in_a_subdirectory_has_its_protected_files_there_too() {
    let w = world();
    let repo = w.root.path().join("repo");
    w.fs.create_dir_all(&repo, Mode::DIR).unwrap();
    w.run(&repo, &["init", "-q", "-b", "main"]);
    w.put(&repo.join("app/a.txt"), "a\n");
    w.put(&repo.join("app/.claude/settings.json"), "{}\n");
    w.run(&repo, &["add", "."]);
    w.run(&repo, &["commit", "-q", "-m", "first"]);
    let tree = w.make(&repo.join("app"));
    let work = tree.work_dir().to_path_buf();
    let top = work.parent().unwrap().to_path_buf();
    assert!(work.ends_with("app"), "{}", work.display());
    let mounts = tree.mounts();
    for name in [".ctxloom", ".mcp.json", ".claude"] {
        assert!(
            !mount_of(&mounts, &work.join(name)).write,
            "{name} in the project's directory"
        );
        assert!(
            !mount_of(&mounts, &top.join(name)).write,
            "{name} at the top"
        );
    }
    // The stand-ins stay out of version control inside, at both places.
    w.run_inside(&tree, &work, &["add", "-A"]);
    assert_eq!(w.run_inside(&tree, &work, &["status", "--porcelain"]), "");
}

#[test]
fn a_commit_on_another_branch_than_the_trees_own_keeps_the_tree_and_names_it() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    w.run(&folder, &["switch", "-q", "-c", "feature"]);
    w.put(&folder.join("b.txt"), "b\n");
    w.run(&folder, &["add", "b.txt"]);
    w.run(&folder, &["commit", "-q", "-m", "on feature"]);
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("kept: {ended:?}")
    };
    assert!(line.contains("feature"), "{line}");
    assert!(line.contains("1 commit"), "{line}");
    assert!(w.exists(&folder.join("b.txt")));
    assert!(w
        .run(&project, &["branch", "--list", "feature"])
        .ends_with("feature"));
}

#[test]
fn a_new_branch_with_a_commit_keeps_the_tree_though_the_head_went_back_to_its_own() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    w.run(&folder, &["switch", "-q", "-c", "scratch"]);
    w.put(&folder.join("c.txt"), "c\n");
    w.run(&folder, &["add", "c.txt"]);
    w.run(&folder, &["commit", "-q", "-m", "on scratch"]);
    w.run(&folder, &["switch", "-q", "ctxloom/swift-otter"]);
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("kept: {ended:?}")
    };
    assert!(line.contains("scratch"), "{line}");
}

#[test]
fn a_branch_that_was_there_before_and_is_ahead_of_the_base_is_not_the_requests() {
    let w = world();
    let project = w.project();
    w.run(&project, &["switch", "-q", "-c", "persons-work"]);
    w.put(&project.join("p.txt"), "p\n");
    w.run(&project, &["add", "p.txt"]);
    w.run(&project, &["commit", "-q", "-m", "the person's own"]);
    w.run(&project, &["switch", "-q", "main"]);
    let tree = w.make(&project);
    let ended = end(&w, tree);
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
}

#[test]
fn a_stand_in_that_is_not_as_it_was_made_is_not_taken_away_and_the_tree_stays_with_it_named() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    // Somebody wrote in what was made empty: it is not ours to delete.
    w.put(&folder.join(".mcp.json"), "{\"servers\": 1}\n");
    let ended = end(&w, tree);
    assert_eq!(
        std::fs::read_to_string(folder.join(".mcp.json")).unwrap(),
        "{\"servers\": 1}\n"
    );
    let Ended::Kept { line, .. } = &ended else {
        panic!("kept: {ended:?}")
    };
    assert!(line.contains(".mcp.json"), "{line}");
}

#[test]
fn an_empty_branch_goes_with_its_tree_though_the_projects_head_moved_somewhere_unrelated() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    // The person's own checkout moves to a line of history that does not hold the base.
    let unrelated = w.run(
        &project,
        &[
            "commit-tree",
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
            "-m",
            "elsewhere",
        ],
    );
    w.run(&project, &["checkout", "-q", "--detach", &unrelated]);
    let ended = end(&w, tree);
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
    assert_eq!(
        w.run(&project, &["branch", "--list", "ctxloom/*"]),
        "",
        "an empty branch stays"
    );
}

#[test]
fn a_tree_whose_folder_was_removed_before_the_end_leaves_neither_branch_nor_a_false_kept() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let folder = tree.work_dir().to_path_buf();
    // A kill between the two removals: the worktree is gone, its branch is not.
    let marker = tree.marker();
    let _ = tree.mounts();
    w.run(
        &project,
        &[
            "worktree",
            "remove",
            "--force",
            &folder.display().to_string(),
        ],
    );
    let again = OneOffTree::from_marker(&marker, &w.root.path().join("data/trees")).unwrap();
    let ended = end(&w, again);
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
    assert_eq!(w.run(&project, &["branch", "--list", "ctxloom/*"]), "");
}

#[test]
fn what_the_box_named_reaches_the_person_with_no_control_character_in_it() {
    use std::os::unix::fs::symlink;
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    // An escape sign in the name of a link that the box put in version control's directory.
    let logs = common_of(&w, &project).join("logs/refs/heads/ctxloom");
    std::fs::create_dir_all(logs.parent().unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&logs);
    symlink("/nowhere", &logs).unwrap();
    symlink("/nowhere", logs.with_file_name("a\x1b[31mred\x1b[0m")).unwrap();
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(!line.chars().any(char::is_control), "{line:?}");
    assert!(
        line.contains("\\x1b[31mred"),
        "the link is still named: {line}"
    );
}

#[test]
fn a_command_of_a_half_done_rebase_with_an_escape_sign_in_it_is_named_and_shown_without_it() {
    let w = world();
    let project = w.project();
    let tree = w.make(&project);
    let own = common_of(&w, &project).join("worktrees/swift-otter");
    w.put(
        &own.join("rebase-merge/git-rebase-todo"),
        "pick 1234567 first\nexec printf '\x1b[2J\x1b]0;owned\x07'\n",
    );
    let ended = end(&w, tree);
    let Ended::Kept { line, .. } = &ended else {
        panic!("{ended:?}")
    };
    assert!(!line.chars().any(char::is_control), "{line:?}");
    assert!(
        line.contains("\\x1b[2J"),
        "the command is still named: {line}"
    );
}

#[test]
fn a_refusal_of_git_with_the_text_of_a_commit_in_it_is_shown_with_no_control_character_and_cut() {
    let said = format!(
        "hook refused: fix \x1b[2Jthe thing\n{}",
        "very long ".repeat(500)
    );
    let line = super::why_kept(&tree_ports::KeptBecause::GitRefused { why: said });
    assert!(!line.chars().any(char::is_control), "{line:?}");
    assert!(line.len() < 1000, "{}", line.len());
}

/// A repository with a project two directories down: `repo/app/sub`.
fn nested(w: &World) -> PathBuf {
    let repo = w.root.path().join("repo");
    w.fs.create_dir_all(&repo, Mode::DIR).unwrap();
    w.run(&repo, &["init", "-q", "-b", "main"]);
    w.put(&repo.join("app/sub/a.txt"), "a\n");
    w.run(&repo, &["add", "."]);
    w.run(&repo, &["commit", "-q", "-m", "first"]);
    repo.join("app/sub")
}

#[test]
fn every_directory_from_the_top_to_the_working_directory_is_kept_in_place_by_a_mount_onto_itself() {
    let w = world();
    let tree = w.make(&nested(&w));
    let work = tree.work_dir().to_path_buf();
    let app = work.parent().unwrap().to_path_buf();
    let top = app.parent().unwrap().to_path_buf();
    let mounts = tree.mounts();
    let at = |p: &Path| mounts.iter().position(|m| m.inside == p);
    for dir in [&app, &work] {
        let m = mount_of(&mounts, dir);
        assert_eq!(&m.outside, dir, "mounted onto itself");
        assert!(m.write, "{} is written in", dir.display());
    }
    // A directory is mounted before what lies in it, and a mount point cannot be moved or removed from inside the box.
    assert!(at(&top) < at(&app) && at(&app) < at(&work));
    assert!(at(&work) < at(&work.join(".mcp.json")));
}

#[test]
fn a_directory_above_the_stand_ins_that_became_a_link_is_not_followed_when_they_are_taken_away() {
    use std::os::unix::fs::symlink;
    let w = world();
    let tree = w.make(&nested(&w));
    let work = tree.work_dir().to_path_buf();
    let app = work.parent().unwrap().to_path_buf();
    // The box could not move `app` while it lived; whoever did it after, left a link to a directory of the person's that holds files
    // with the names and the (empty) contents of the stand-ins.
    let persons = w.root.path().join("persons");
    w.put(&persons.join("sub/.mcp.json"), "");
    w.put(&persons.join(".mcp.json"), "");
    std::fs::rename(&app, w.root.path().join("moved")).unwrap();
    symlink(&persons, &app).unwrap();
    let ended = end(&w, tree);
    assert!(w.exists(&persons.join("sub/.mcp.json")), "{ended:?}");
    assert!(w.exists(&persons.join(".mcp.json")), "{ended:?}");
    let Ended::Kept { line, .. } = &ended else {
        panic!("a link above the stand-ins keeps the tree: {ended:?}")
    };
    assert!(line.contains("app"), "{line}");
}
