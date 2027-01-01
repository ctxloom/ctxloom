//! The bring-in over real git in temporary projects, with a stand-in for the second box that runs the box's own command on this machine
//! (its repository is one that ctxloom made in the test, so that nothing of an agent runs here; what an agent plants is tried on real
//! podman, where the second box is a box). The project is looked at for what the bring-in leaves in it.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests run the second box's own command on this machine and read the project's objects as files"
)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use container_ports::fakes::FakeRuntime;
use container_ports::{ContainerRuntime, Cut, Runtime, Runtimes as _, StreamOutcome};
use file_system::Kind;
use git_cli::Invocation;

use super::{Bring, Brought, Limits};
use crate::container::test_world::{host_second_box, Overrides};
use crate::container::test_world::{world, World};
use crate::container::tree::OneOffTree;

struct Rig {
    w: World,
    project: PathBuf,
    tree: OneOffTree,
    fake: Arc<FakeRuntime>,
    /// What a mode of the second box says on its output in place of what it wrote.
    says: Overrides,
    /// A real runtime, for a test on real podman: the second box is then a real box.
    real: Option<Arc<dyn ContainerRuntime>>,
}

fn rig(init: &[&str]) -> Rig {
    let w = world();
    let project = w.project(init);
    let tree = w.make(&project);
    let fake = Arc::new(FakeRuntime::new(Runtime::Podman));
    let says: Overrides = Arc::default();
    host_second_box(&fake, w.root.path().join("scratch"), Arc::clone(&says));
    Rig {
        w,
        project,
        tree,
        fake,
        says,
        real: None,
    }
}

impl Rig {
    fn inside(&self, args: &[&str]) -> String {
        self.w.inside(&self.tree, args)
    }

    /// A commit inside, of a file of its own.
    fn commit(&self, name: &str) {
        self.w
            .put(&self.tree.folder().join(name), &format!("{name}\n"));
        self.inside(&["add", name]);
        self.inside(&["commit", "-q", "-m", name]);
    }

    fn site(&self) -> tree_ports::WorkerSite {
        self.w.site(&self.project)
    }

    fn image(&self) -> &str {
        match self.real {
            Some(_) => REAL_IMAGE,
            None => "sha256:image",
        }
    }

    fn bring_with(&self, limits: Limits) -> Brought {
        self.bring_as_with("o1", limits)
    }

    fn bring_as(&self, owner: &str) -> Brought {
        self.bring_as_with(owner, Limits::default())
    }

    fn bring_as_with(&self, owner: &str, limits: Limits) -> Brought {
        let site = self.site();
        Bring {
            fs: &self.w.fs,
            git: &self.w.git,
            runtime: self.real.as_deref().unwrap_or(&*self.fake),
            image: self.image(),

            owner,
            site: &site,
            repository: self.tree.repository(),
            folder: self.tree.folder(),
            branch: self.tree.branch(),
            base: self.tree.base(),
            limits,
        }
        .run()
    }

    fn bring(&self) -> Brought {
        self.bring_with(Limits::default())
    }

    fn project_git(&self, args: &[&str]) -> String {
        self.w.run(&self.project, args)
    }

    fn branch_tip(&self, name: &str) -> String {
        self.project_git(&["rev-parse", &format!("refs/heads/{name}")])
    }

    /// Everything of the project's version control but the worktrees' own: what a refused bring-in may not change.
    fn project_state(&self) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        let mut pending = vec![self.project.join(".git")];
        while let Some(dir) = pending.pop() {
            for e in self.w.fs.read_dir(&dir).unwrap() {
                let path = dir.join(&e.name);
                if e.kind == Kind::Dir {
                    pending.push(path);
                } else {
                    out.push((path.clone(), self.w.fs.symlink_metadata(&path).unwrap().len));
                }
            }
        }
        out.sort();
        out
    }
}

fn said(brought: &Brought) -> String {
    brought.lines.join("\n")
}

/// What the agent committed in its own repository is on its branch in the project after the bring-in, the worktree shows only what is
/// not committed, the ref of ours names the last tip, and the repository can go.
#[test]
fn the_commits_come_onto_the_branch_and_the_worktree_shows_what_is_not_committed() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.commit("c2");
    rig.w
        .put(&rig.tree.folder().join("loose"), "not committed\n");
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(
        brought.lines.is_empty(),
        "nothing to say of a plain one: {brought:?}"
    );
    let inside = rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"]);
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), inside);
    assert_eq!(
        rig.project_git(&["rev-list", "--count", "main..ctxloom/swift-otter"]),
        "2"
    );
    assert_eq!(
        rig.project_git(&["rev-parse", "refs/ctxloom/in/swift-otter"]),
        inside
    );
    // Outside, in the worktree itself, git shows what is not committed and nothing else.
    assert_eq!(
        rig.w.run(
            rig.tree.folder(),
            &["status", "--porcelain", "--untracked-files=no"]
        ),
        ""
    );
    assert!(rig
        .w
        .run(rig.tree.folder(), &["status", "--porcelain"])
        .lines()
        .any(|l| l == "?? loose"));
    // The second box was one, of the same image, with nothing writable, and it was given the start's refs.
    let streams = rig.fake.state().streams.clone();
    assert!(!streams.is_empty());
    let first = &streams[0];
    assert_eq!(first.image, "sha256:image");
    assert!(first
        .labels
        .contains(&("io.ctxloom.next.owner".to_owned(), "o1".to_owned())));
    assert!(first.read_only.contains(&rig.tree.repository().path()));
    assert!(!first
        .read_only
        .iter()
        .any(|p| p.starts_with(rig.tree.folder())));
}

/// Nothing committed: nothing changes, and nothing is said.
#[test]
fn nothing_committed_changes_nothing_and_says_nothing() {
    let rig = rig(&[]);
    let before = rig.branch_tip("ctxloom/swift-otter");
    let state = rig.project_state();
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(brought.lines.is_empty(), "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), before);
    assert_eq!(rig.project_state(), state);
}

/// A kill between the fetch and the move of the branch leaves the bundle of the next time empty: the branch is moved all the same, to
/// where the box says it stands. The obvious `--not --all` would never move it.
#[test]
fn a_kill_after_the_fetch_and_before_the_move_is_made_good_by_the_next_bring_in() {
    let rig = rig(&[]);
    rig.commit("c1");
    // The commit is in the project under the ref of ours, as after step 4; the branch was not moved.
    rig.project_git(&[
        "fetch",
        "-q",
        rig.tree.repository().path().to_str().unwrap(),
        "+refs/heads/ctxloom/swift-otter:refs/ctxloom/in/swift-otter",
    ]);
    assert_ne!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.project_git(&["rev-parse", "refs/ctxloom/in/swift-otter"])
    );
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
}

/// A branch that was moved to a commit that the project has already (a child's, brought in before) is moved, though nothing in its
/// range is new.
#[test]
fn a_branch_moved_on_to_a_commit_the_project_has_is_moved_too() {
    let rig = rig(&[]);
    rig.project_git(&["branch", "child", "main"]);
    rig.w.put(&rig.project.join("child.txt"), "child\n");
    rig.project_git(&["checkout", "-q", "child"]);
    rig.project_git(&["add", "child.txt"]);
    rig.project_git(&["commit", "-q", "-m", "child's"]);
    rig.project_git(&["checkout", "-q", "main"]);
    let child = rig.branch_tip("child");
    // Inside, the box fetches it and fast-forwards to it.
    rig.inside(&[
        "fetch",
        "-q",
        "project",
        "refs/heads/child:refs/remotes/project/child",
    ]);
    rig.inside(&["merge", "-q", "--ff-only", "refs/remotes/project/child"]);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), child);
}

/// A branch that was moved back is known by the box's word, and a history that does not come from the commit the request started at
/// is brought in all the same and said.
#[test]
fn a_branch_moved_back_is_moved_back_and_a_history_that_is_another_one_is_said() {
    let rig = rig(&[]);
    let base = rig.branch_tip("ctxloom/swift-otter");
    rig.commit("c1");
    assert!(rig.bring().lines.is_empty());
    // Moved back to where it started: nothing new, the branch moves, nothing is said of the history.
    rig.inside(&["reset", "-q", "--hard", &base]);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), base);
    assert!(brought.lines.is_empty(), "{brought:?}");
    // Moved back by one commit before the start and committed there: another history.
    rig.inside(&["reset", "-q", "--hard", &format!("{base}~1")]);
    rig.commit("c2");
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
    assert!(
        said(&brought).contains("does not come from the commit at which it started"),
        "{brought:?}"
    );
    // A new history without a parent says the same.
    rig.inside(&["checkout", "-q", "--orphan", "fresh"]);
    rig.inside(&["rm", "-rfq", "."]);
    rig.commit("c3");
    rig.inside(&["branch", "-M", "ctxloom/swift-otter"]);
    let brought = rig.bring();
    assert!(
        said(&brought).contains("does not come from the commit at which it started"),
        "{brought:?}"
    );
}

/// Another branch, a stash entry, a commit that HEAD alone is on, and a tag: the branches and the stash come as numbered branches
/// beside its own, what the agent called them is said, a tag is only named, and no name of the agent's is in the project.
#[test]
fn other_branches_and_the_stash_come_numbered_and_a_tag_is_only_named() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.inside(&["branch", "try-two", "main"]);
    rig.inside(&["switch", "-q", "try-two"]);
    rig.commit("t2");
    // A branch that was there at the start and moved.
    rig.inside(&["switch", "-q", "old"]);
    rig.commit("o1");
    rig.w.put(&rig.tree.folder().join("stashed"), "s\n");
    rig.inside(&["add", "stashed"]);
    rig.inside(&["stash", "-q"]);
    rig.inside(&["tag", "v9", "try-two"]);
    rig.inside(&["switch", "-q", "--detach", "try-two"]);
    rig.commit("d1");
    let before_tags = rig.project_git(&["tag", "--list"]);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    let said = said(&brought);
    assert!(
        said.contains("try-two") && said.contains("ctxloom/swift-otter-"),
        "{said}"
    );
    assert!(said.contains("v9"), "a tag is named: {said}");
    let branches = rig.project_git(&["branch", "--list", "ctxloom/*", "--format=%(refname:short)"]);
    let names: Vec<&str> = branches.lines().collect();
    // Its own, and the branch try-two, the branch old, the stash entry, and the head: 5 in all.
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(names.contains(&"ctxloom/swift-otter-2"), "{names:?}");
    assert!(
        rig.project_git(&["branch", "--list", "try-two", "release"])
            .is_empty(),
        "no name of the agent's is in the project"
    );
    assert_eq!(
        rig.project_git(&["tag", "--list"]),
        before_tags,
        "no tag came"
    );
    // The branch that was moved has the commit; the one that was there before is as it was.
    assert_eq!(
        rig.project_git(&["log", "-1", "--format=%s", "old"]),
        "first"
    );
    let all = names
        .iter()
        .map(|n| rig.project_git(&["log", "-1", "--format=%s", n]))
        .collect::<Vec<_>>();
    for wanted in ["c1", "t2", "o1", "d1"] {
        assert!(all.iter().any(|s| s == wanted), "{wanted} in {all:?}");
    }
    // Nothing of the throwaway refs is left.
    assert_eq!(
        rig.project_git(&["for-each-ref", "refs/ctxloom/", "--format=%(refname)"]),
        "refs/ctxloom/in/swift-otter"
    );
}

/// Damage in another branch does not hold up its own, and the damage is said with the name of the branch.
#[test]
fn damage_in_another_branch_does_not_hold_up_its_own() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.inside(&["branch", "try-two", "main"]);
    rig.inside(&["switch", "-q", "try-two"]);
    rig.commit("t2");
    // The other bundle is cut short: its header is there and its pack is not whole. Made once by git, and then damaged.
    let out = Command::new("sh")
        .args([
            "-c",
            "git bundle create - refs/heads/try-two --not refs/heads/main",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_DIR", rig.tree.repository().path())
        .output()
        .unwrap();
    assert!(out.status.success());
    let mut damaged = out.stdout;
    let keep = damaged.len() - 12;
    damaged.truncate(keep);
    rig.says
        .lock()
        .unwrap()
        .insert("others".to_owned(), damaged);
    let state_before_tip = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring();
    assert_ne!(
        rig.branch_tip("ctxloom/swift-otter"),
        state_before_tip,
        "its own came in"
    );
    assert!(
        brought
            .stays
            .as_deref()
            .is_some_and(|s| s.contains("try-two")),
        "the repository stays, with the damaged branch named: {brought:?}"
    );
    assert!(said(&brought).contains("try-two"), "{brought:?}");
}

/// A planted tree with a `.git` in it is refused, and the project has no object, no ref and no file that it had not before.
#[test]
fn a_planted_tree_with_a_dot_git_in_it_is_refused_and_leaves_nothing_in_the_project() {
    let rig = rig(&[]);
    let planted = planted_bundle(&rig);
    rig.says.lock().unwrap().insert("own".to_owned(), planted);
    let before = rig.project_state();
    let tip = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring();
    assert!(
        brought
            .stays
            .as_deref()
            .is_some_and(|s| s.contains("git refused") && s.contains("hasDot")),
        "{brought:?}"
    );
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
    assert_eq!(
        rig.project_state(),
        before,
        "not a file of the project changed"
    );
}

/// What kind of bundle is read is told by its first lines alone, before git is asked.
#[test]
fn a_stream_that_is_not_a_plain_bundle_of_the_projects_kind_is_refused_before_git_reads_it() {
    for (bytes, word) in [
        (b"# v3 git bundle\n@filter=blob:none\n\n".to_vec(), "v2"),
        (b"just some text\n".to_vec(), "bundle"),
        (b"PACK\0\0\0".to_vec(), "bundle"),
        (b"# v2 git bundle\n".to_vec(), "bundle"),
    ] {
        let rig = rig(&[]);
        rig.says.lock().unwrap().insert("own".to_owned(), bytes);
        let state = rig.project_state();
        let brought = rig.bring();
        let why = brought.stays.clone().unwrap_or_default();
        assert!(why.contains(word), "{word}: {brought:?}");
        assert_eq!(rig.project_state(), state);
    }
}

/// A second box that fails, ends by the runtime's word, is cut by its size or its time, or is refused by the runtime leaves the
/// repository where it is, says why, and changes nothing of the project.
#[test]
fn a_second_box_that_fails_leaves_the_repository_and_the_project_as_they_are() {
    for (which, word) in [
        ("exit", "exit"),
        ("too-long", "more than"),
        ("timed-out", "time"),
        ("refused", "runtime"),
    ] {
        let rig = rig(&[]);
        rig.commit("c1");
        let state = rig.project_state();
        rig.fake.state().on_stream = Some(Box::new(move |_, _| match which {
            "exit" => Ok(StreamOutcome {
                exit: Some(3),
                stderr: "git said no".to_owned(),
                bytes: 0,
                cut: None,
            }),
            "too-long" => Ok(StreamOutcome {
                exit: None,
                stderr: String::new(),
                bytes: 10,
                cut: Some(Cut::TooLong),
            }),
            "timed-out" => Ok(StreamOutcome {
                exit: None,
                stderr: String::new(),
                bytes: 0,
                cut: Some(Cut::TimedOut),
            }),
            _ => Err(container_ports::RuntimeError::Unexpected {
                runtime: "podman".to_owned(),
                what: "no socket".to_owned(),
            }),
        }));
        let brought = rig.bring();
        let why = brought.stays.clone().unwrap_or_default();
        assert!(why.contains(word), "{which}: {brought:?}");
        assert_eq!(rig.project_state(), state);
        assert!(rig.tree.repository().path().exists());
    }
}

/// A rebase that was half done in the box is said, with its files still there.
#[test]
fn a_rebase_that_was_half_done_is_said() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.w
        .fs
        .create_dir_all(
            &rig.tree.repository().path().join("rebase-merge"),
            os::Mode::DIR,
        )
        .unwrap();
    let brought = rig.bring();
    assert!(
        said(&brought).contains("a rebase was half done"),
        "{brought:?}"
    );
    assert_eq!(brought.stays, None, "the commits are in: {brought:?}");
}

/// What the box names reaches the person with no control character in it: a branch with a character that turns text is shown as its
/// code.
#[test]
fn what_the_box_named_is_shown_with_nothing_that_turns_the_text() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.inside(&["branch", "evil\u{202e}name", "main"]);
    rig.inside(&["switch", "-q", "evil\u{202e}name"]);
    rig.commit("e1");
    rig.inside(&["tag", "tag\u{202e}x"]);
    let brought = rig.bring();
    let text = said(&brought);
    assert!(!text.contains('\u{202e}'), "{text:?}");
    assert!(text.contains("\\u{202e}"), "{text:?}");
}

/// A bring-in that is made again (a kill before the repository went) changes nothing and brings in nothing twice: the branches that came
/// numbered are not made a second time.
#[test]
fn a_bring_in_made_again_brings_nothing_in_twice() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.inside(&["branch", "try-two", "main"]);
    rig.inside(&["switch", "-q", "try-two"]);
    rig.commit("t2");
    let first = rig.bring();
    assert_eq!(first.stays, None, "{first:?}");
    let branches = rig.project_git(&["branch", "--list", "ctxloom/*"]);
    let again = rig.bring();
    assert_eq!(again.stays, None, "{again:?}");
    assert!(again.lines.is_empty(), "{again:?}");
    assert_eq!(
        rig.project_git(&["branch", "--list", "ctxloom/*"]),
        branches
    );
}

/// A kill after the branch was moved and before the index of the tree was made to agree with it is made good by the next bring-in,
/// which finds the mark that it was not finished.
#[test]
fn a_kill_between_the_move_of_the_branch_and_the_index_is_made_good_by_the_next_bring_in() {
    let rig = rig(&[]);
    rig.commit("c1");
    let tip = rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"]);
    rig.project_git(&[
        "fetch",
        "-q",
        rig.tree.repository().path().to_str().unwrap(),
        "+refs/heads/ctxloom/swift-otter:refs/ctxloom/in/swift-otter",
    ]);
    rig.project_git(&["update-ref", "refs/heads/ctxloom/swift-otter", &tip]);
    rig.w.put(&rig.tree.repository().dir().join("moving"), "");
    let stale = rig.w.run(
        rig.tree.folder(),
        &["status", "--porcelain", "--untracked-files=no"],
    );
    assert!(
        !stale.is_empty(),
        "the index is behind the branch: {stale:?}"
    );
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.w.run(
            rig.tree.folder(),
            &["status", "--porcelain", "--untracked-files=no"]
        ),
        ""
    );
    assert!(!rig.tree.repository().dir().join("moving").exists());
}

/// A project with SHA-256 names has its commits brought in from a bundle of the version that carries them.
#[test]
fn a_project_with_sha256_names_has_its_commits_brought_in_too() {
    let rig = rig(&["--object-format=sha256"]);
    rig.commit("c1");
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
}

/// A bring-in with a tiny time for git is given up and says so: the repository stays.
#[test]
fn a_bring_in_whose_git_is_given_no_time_is_given_up_and_the_repository_stays() {
    let rig = rig(&[]);
    rig.commit("c1");
    let state = rig.project_state();
    let brought = rig.bring_with(Limits {
        git: Duration::from_nanos(1),
        ..Limits::default()
    });
    assert!(
        brought.stays.as_deref().is_some_and(|s| s.contains("time")),
        "{brought:?}"
    );
    assert_eq!(rig.project_state(), state);
}

/// A bundle of a commit with a tree that names `.git`: made in a scratch repository, with the name that the branch of the request has.
fn planted_bundle(rig: &Rig) -> Vec<u8> {
    let scratch = rig.w.root.path().join("maker");
    rig.w.fs.create_dir_all(&scratch, os::Mode::DIR).unwrap();
    rig.w.run(&scratch, &["init", "-q", "-b", "main"]);
    let blob = hash(
        rig,
        &scratch,
        &["hash-object", "-w", "--stdin"],
        b"planted\n",
    );
    let mut entry = b"100644 .git\0".to_vec();
    entry.extend(
        (0..blob.len() / 2).map(|i| u8::from_str_radix(&blob[2 * i..2 * i + 2], 16).unwrap()),
    );
    let tree = hash(
        rig,
        &scratch,
        &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
        &entry,
    );
    let commit = rig
        .w
        .run(&scratch, &["commit-tree", &tree, "-m", "planted"]);
    rig.w.run(
        &scratch,
        &["update-ref", "refs/heads/ctxloom/swift-otter", &commit],
    );
    let out = Command::new("git")
        .args(["bundle", "create", "-", "refs/heads/ctxloom/swift-otter"])
        .current_dir(&scratch)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

fn hash(rig: &Rig, dir: &Path, args: &[&str], stdin: &[u8]) -> String {
    let ran = rig
        .w
        .git
        .run(&Invocation {
            stdin: Some(stdin),
            ..Invocation::new(Some(dir), args)
        })
        .unwrap();
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

/// The image of the real tests, in the storage that the person of the test keeps them in.
const REAL_IMAGE: &str = "localhost/ctxloom-next-base:own";

/// The real podman of the test's storage: `NEXT_REAL_CONTAINERS_HOME/home` holds the images.
fn real_runtime(images: &Path) -> Option<Arc<dyn ContainerRuntime>> {
    let has = Command::new("podman")
        .args(["image", "exists", REAL_IMAGE])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", images.join("home"))
        .env(
            "XDG_RUNTIME_DIR",
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
        )
        .status()
        .is_ok_and(|s| s.success());
    if !has {
        return None;
    }
    let env = Arc::new(process_env::EnvSnapshot::of(vec![
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("HOME".to_owned(), images.join("home").display().to_string()),
        (
            "XDG_RUNTIME_DIR".to_owned(),
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
        ),
    ]));
    let fs: Arc<dyn file_system::Fs> =
        Arc::new(file_system::Os::new(os::host(), Path::new(os::host().flavor().top())).unwrap());
    let scratch = std::env::temp_dir().join("real-bring-scratch");
    Some(container_host::HostRuntimes::from_env(fs, env, scratch).open(Runtime::Podman))
}

/// Boxes that carry this test's label and are still there: none may be.
fn real_boxes_left(images: &Path) -> String {
    let out = Command::new("podman")
        .args([
            "ps",
            "-a",
            "--filter",
            "label=io.ctxloom.next.owner=leaf-real",
            "--format",
            "{{.Names}}",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", images.join("home"))
        .env(
            "XDG_RUNTIME_DIR",
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
        )
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// On real podman: a commit made in the box's repository is brought out by a real second box (no network, the repository read-only) and
/// is on the request's branch in the project, with nothing left of the box.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_a_commit_in_the_repository_is_brought_out_by_a_second_box() {
    let Some(images) = std::env::var_os("NEXT_REAL_CONTAINERS_HOME").map(PathBuf::from) else {
        return;
    };
    let Some(runtime) = real_runtime(&images) else {
        return;
    };
    let mut rig = rig(&[]);
    rig.real = Some(runtime);
    rig.commit("c1");
    rig.inside(&["tag", "v9"]);
    rig.inside(&["branch", "try-two"]);
    let brought = rig.bring_as("leaf-real");
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
    assert!(said(&brought).contains("v9"), "{brought:?}");
    assert_eq!(real_boxes_left(&images), "");
}
