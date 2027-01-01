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
        "refs/ctxloom/at/swift-otter\nrefs/ctxloom/in/swift-otter"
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
            "git update-ref refs/b/try-two refs/heads/try-two && git bundle create - refs/b/try-two --not refs/heads/main",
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
fn real_boxes_left(images: &Path, owner: &str) -> String {
    let out = Command::new("podman")
        .args([
            "ps",
            "-a",
            "--filter",
            &format!("label=io.ctxloom.next.owner={owner}"),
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
    let brought = rig.bring_as("leaf-real-a");
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
    assert!(said(&brought).contains("v9"), "{brought:?}");
    assert_eq!(real_boxes_left(&images, "leaf-real-a"), "");
}

// The rows of the table of what is planted (the design's section 2, and the scenarios of ISO-WORK-002): each is a commit that the
// agent can make in its own repository, or a bundle that a lying box could write, and what the bring-in makes of it.

/// `git args` with the box's repository as the git directory and `stdin`: the plumbing with which a commit of any shape is made there.
fn plumbing(rig: &Rig, args: &[&str], stdin: &[u8]) -> String {
    let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![(
        "GIT_DIR".into(),
        rig.tree.repository().path().into_os_string(),
    )];
    let ran = rig
        .w
        .git
        .run(&Invocation {
            stdin: Some(stdin),
            extra_env: &extra,
            ..Invocation::new(Some(rig.tree.folder()), args)
        })
        .unwrap_or_else(|e| panic!("git {args:?}: {e:?}"));
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

/// One entry of a tree made by hand: its mode, its name and what it holds (a file's content, a link's target).
struct Entry(&'static str, &'static str, &'static [u8]);

/// A commit on the request's own branch, in the box's repository, whose tree holds `entries` exactly as they are written (git's own
/// tool would refuse some of the names).
fn plant(rig: &Rig, entries: &[Entry]) {
    let mut tree = Vec::new();
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by_key(|e| e.1);
    for Entry(mode, name, content) in sorted {
        let id = if *mode == "40000" {
            plumbing(rig, &["hash-object", "-w", "-t", "tree", "--stdin"], b"")
        } else {
            plumbing(rig, &["hash-object", "-w", "--stdin"], content)
        };
        tree.extend(format!("{mode} {name}\0").into_bytes());
        tree.extend(
            (0..id.len() / 2).map(|i| u8::from_str_radix(&id[2 * i..2 * i + 2], 16).unwrap()),
        );
    }
    let tree_id = plumbing(
        rig,
        &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
        &tree,
    );
    let parent = plumbing(rig, &["rev-parse", "refs/heads/ctxloom/swift-otter"], b"");
    let commit = plumbing(
        rig,
        &["commit-tree", &tree_id, "-p", &parent, "-m", "planted"],
        b"",
    );
    plumbing(
        rig,
        &["update-ref", "refs/heads/ctxloom/swift-otter", &commit],
        b"",
    );
}

/// What a refused bring-in leaves of the project: nothing (no object, no ref, no file), the branch where it was, and the repository and
/// its reason named.
fn refused(rig: &Rig, word: &str) {
    let before = rig.project_state();
    let tip = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring();
    let why = brought.stays.clone().unwrap_or_default();
    assert!(why.contains(word), "{word}: {brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
    assert_eq!(
        rig.project_state(),
        before,
        "not a file of the project changed"
    );
}

/// A tree with a `.git` or a `..` in it, and a `.gitmodules` with a command, a bad name or a link: each is refused by git's own checks,
/// and the project has nothing of it.
#[test]
fn a_tree_with_a_dot_git_a_dot_dot_or_a_bad_dot_gitmodules_is_refused_and_leaves_nothing() {
    let rows: [(&str, Vec<Entry>, &str); 5] = [
        (".git", vec![Entry("100644", ".git", b"x")], "hasDot"),
        ("..", vec![Entry("40000", "..", b"")], "hasDotdot"),
        (
            ".gitmodules with a command",
            vec![Entry(
                "100644",
                ".gitmodules",
                b"[submodule \"x\"]\n\tpath = x\n\turl = https://example.invalid/x\n\tupdate = !touch /tmp/pwned\n",
            )],
            "gitmodulesUpdate",
        ),
        (
            ".gitmodules with a bad name",
            vec![Entry(
                "100644",
                ".gitmodules",
                b"[submodule \"../../x\"]\n\tpath = x\n\turl = https://example.invalid/x\n",
            )],
            "gitmodulesName",
        ),
        (
            ".gitmodules as a link",
            vec![Entry("120000", ".gitmodules", b"/etc/passwd")],
            "gitmodulesSymlink",
        ),
    ];
    for (row, entries, word) in rows {
        let rig = rig(&[]);
        plant(&rig, &entries);
        let before = rig.project_state();
        let tip = rig.branch_tip("ctxloom/swift-otter");
        let brought = rig.bring();
        let why = brought.stays.clone().unwrap_or_default();
        assert!(why.contains("git refused"), "{row}: {brought:?}");
        assert!(why.contains(word), "{row}: {brought:?}");
        assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip, "{row}");
        assert_eq!(
            rig.project_state(),
            before,
            "{row}: the project is as it was"
        );
    }
}

/// A link to `/etc/passwd`, and a `.gitattributes` that names filters, come in like any branch: nobody checks them out but the person,
/// and nothing is run outside.
#[test]
fn a_link_to_a_file_outside_and_a_gitattributes_with_filters_come_in_like_any_branch() {
    let rig = rig(&[]);
    plant(
        &rig,
        &[
            Entry("120000", "passwd", b"/etc/passwd"),
            Entry("100644", ".gitattributes", b"* filter=pwn\n"),
        ],
    );
    let marker = rig.w.root.path().join("filter-ran");
    // The box's own configuration names the filter; it is never read outside.
    plumbing(
        &rig,
        &[
            "config",
            "filter.pwn.clean",
            &format!("touch {}; cat", marker.display()),
        ],
        b"",
    );
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.project_git(&["show", "ctxloom/swift-otter:passwd"]),
        "/etc/passwd"
    );
    assert!(!marker.exists(), "a filter of the box ran outside");
}

/// A file whose content was damaged in the box's repository after the commit: the second box cannot pack it, and nothing comes in.
#[test]
fn a_file_whose_content_was_damaged_in_its_repository_is_refused_and_leaves_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig(&[]);
    rig.commit("c1");
    let blob = rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter:c1"]);
    let object = rig
        .tree
        .repository()
        .path()
        .join("objects")
        .join(&blob[..2])
        .join(&blob[2..]);
    std::fs::set_permissions(&object, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&object, b"not a zlib stream at all").unwrap();
    refused(&rig, "exit code");
}

/// A bundle of the box's own branch, made by git, as the second box makes it, on this machine.
fn bundle_of(rig: &Rig, refs: &[&str]) -> Vec<u8> {
    let base = rig.branch_tip("ctxloom/swift-otter");
    let mut args = vec!["bundle", "create", "-"];
    args.extend(refs);
    args.extend(["--not", &base]);
    Command::new("git")
        .args(&args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_DIR", rig.tree.repository().path())
        .output()
        .map(|o| o.stdout)
        .unwrap()
}

/// Where the head of a bundle ends and its pack begins.
fn head_end(bytes: &[u8]) -> usize {
    bytes.windows(2).position(|w| w == b"\n\n").unwrap() + 2
}

/// What a lying box could write in place of a bundle: a damaged pack, an object that is missing, a prerequisite that the project does
/// not have, an id in the head that no object has. Git refuses each.
#[test]
fn a_damaged_pack_a_missing_object_an_unknown_prerequisite_and_a_false_id_are_refused() {
    // A damaged pack: cut short.
    let rig1 = rig(&[]);
    rig1.commit("c1");
    let mut bytes = bundle_of(&rig1, &["refs/heads/ctxloom/swift-otter"]);
    bytes.truncate(bytes.len() - 12);
    rig1.says.lock().unwrap().insert("own".to_owned(), bytes);
    refused(&rig1, "git refused");
    // An unknown prerequisite.
    let rig2 = rig(&[]);
    rig2.commit("c1");
    let mut bytes = bundle_of(&rig2, &["refs/heads/ctxloom/swift-otter"]);
    let first = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    let fake = format!("-{} nothing\n", "1".repeat(40));
    bytes.splice(first..first, fake.into_bytes());
    rig2.says.lock().unwrap().insert("own".to_owned(), bytes);
    refused(&rig2, "git refused");
    // An id in the head that no object has.
    let rig3 = rig(&[]);
    rig3.commit("c1");
    let bytes = bundle_of(&rig3, &["refs/heads/ctxloom/swift-otter"]);
    let tip = rig3.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"]);
    let text = String::from_utf8_lossy(&bytes[..head_end(&bytes)]).into_owned();
    let mut lied = text.replace(&tip, &"2".repeat(40)).into_bytes();
    lied.extend_from_slice(&bytes[head_end(&bytes)..]);
    rig3.says.lock().unwrap().insert("own".to_owned(), lied);
    refused(&rig3, "git refused");
    // An object that is missing: the pack holds the commit and its tree and not the file.
    let rig4 = rig(&[]);
    rig4.commit("c1");
    let bytes = bundle_of(&rig4, &["refs/heads/ctxloom/swift-otter"]);
    let base4 = rig4.branch_tip("ctxloom/swift-otter");
    let listed = plumbing(
        &rig4,
        &[
            "rev-list",
            "--objects",
            "refs/heads/ctxloom/swift-otter",
            "--not",
            &base4,
        ],
        b"",
    );
    let blob = plumbing(
        &rig4,
        &["rev-parse", "refs/heads/ctxloom/swift-otter:c1"],
        b"",
    );
    let kept: String = listed
        .lines()
        .filter(|l| !l.starts_with(&blob))
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let pack = Command::new("git")
        .args(["pack-objects", "--stdout"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_DIR", rig4.tree.repository().path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map(|mut child| {
            use std::io::Write as _;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(kept.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap().stdout
        })
        .unwrap();
    let mut short = bytes[..head_end(&bytes)].to_vec();
    short.extend(pack);
    rig4.says.lock().unwrap().insert("own".to_owned(), short);
    refused(&rig4, "git refused");
}

/// A bundle that names other refs beside the one asked for: only that one is taken; the others are not in the project.
#[test]
fn other_refs_in_a_bundle_are_not_taken() {
    let rig = rig(&[]);
    rig.commit("c1");
    rig.inside(&["branch", "extra"]);
    rig.inside(&["tag", "x"]);
    let bundle = bundle_of(
        &rig,
        &[
            "refs/heads/ctxloom/swift-otter",
            "refs/heads/extra",
            "refs/tags/x",
        ],
    );
    rig.says.lock().unwrap().insert("own".to_owned(), bundle);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
    assert_eq!(rig.project_git(&["branch", "--list", "extra"]), "");
    assert_eq!(rig.project_git(&["tag", "--list", "x"]), "");
}

/// A bundle of the version that asks for a filter is refused by its head, and leaves no promise of objects in the project; and the
/// project's own objects are as they were after any bring-in: a pack names no ids, so content cannot come in under a known one.
#[test]
fn a_bundle_that_asks_for_a_filter_is_refused_and_a_known_object_is_never_changed() {
    let sha = rig(&["--object-format=sha256"]);
    let head = b"# v3 git bundle\n@object-format=sha256\n@filter=blob:none\n\n".to_vec();
    sha.says.lock().unwrap().insert("own".to_owned(), head);
    refused(&sha, "@filter");
    let dir = sha.project.join(".git/objects/pack");
    let promisors: Vec<String> = std::fs::read_dir(&dir)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".promisor"))
                .collect()
        })
        .unwrap_or_default();
    assert!(promisors.is_empty(), "{promisors:?}");

    let rig = rig(&[]);
    let known = rig.project_git(&["rev-parse", "main:a.txt"]);
    let content = rig.project_git(&["cat-file", "blob", &known]);
    rig.commit("c1");
    assert_eq!(rig.bring().stays, None);
    assert_eq!(rig.project_git(&["cat-file", "blob", &known]), content);
    assert_eq!(rig.project_git(&["fsck", "--full", "--no-dangling"]), "");
}

/// A bomb: a file of zeros that is small in the bundle and large when it is unpacked. The size of the stream does not help; the time of
/// git's step does: it is ended, and the project has nothing of it.
#[test]
fn a_bundle_that_unpacks_into_far_more_than_it_weighs_is_given_up_at_the_time_of_git() {
    let rig = rig(&[]);
    let big = rig.tree.folder().join("zeros");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(256 * 1024 * 1024)
        .unwrap();
    rig.inside(&["add", "zeros"]);
    rig.inside(&["commit", "-q", "-m", "zeros"]);
    let state = rig.project_state();
    let brought = rig.bring_with(Limits {
        git: Duration::from_millis(150),
        ..Limits::default()
    });
    assert!(
        brought.stays.as_deref().is_some_and(|s| s.contains("time")),
        "{brought:?}"
    );
    assert_eq!(rig.project_state(), state);
}

/// A git pack of two objects that a few kilobytes hold and that git expands into `result_mib` mebibytes: a base of one mebibyte of zeros, and
/// a delta that copies the whole of it `result_mib` times. Its zlib streams are stored blocks, so that nothing but the checksum of the pack
/// needs a program of the machine.
fn delta_bomb_pack(rig: &Rig, result_mib: usize) -> (Vec<u8>, String) {
    fn stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut blocks = data.chunks(65535).peekable();
        while let Some(block) = blocks.next() {
            out.push(u8::from(blocks.peek().is_none()));
            out.extend((block.len() as u16).to_le_bytes());
            out.extend((!(block.len() as u16)).to_le_bytes());
            out.extend(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in data {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        out.extend(((b << 16) | a).to_be_bytes());
        out
    }
    fn header(kind: u8, mut size: usize) -> Vec<u8> {
        let mut byte = (kind << 4) | (size & 15) as u8;
        size >>= 4;
        let mut out = Vec::new();
        while size > 0 {
            out.push(byte | 0x80);
            byte = (size & 0x7f) as u8;
            size >>= 7;
        }
        out.push(byte);
        out
    }
    fn varint(mut n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }
    let base = vec![0u8; 1 << 20];
    let base_id = plumbing(rig, &["hash-object", "--stdin"], &base);
    // Copy 0x100000 bytes from offset 0: the flag byte says that the third size byte follows.
    let mut delta = varint(1 << 20);
    delta.extend(varint(result_mib << 20));
    for _ in 0..result_mib {
        delta.extend([0xc0, 0x10]);
    }
    let mut pack = b"PACK".to_vec();
    // Version 2, and two objects.
    pack.extend(2u32.to_be_bytes());
    pack.extend(2u32.to_be_bytes());
    pack.extend(header(3, base.len()));
    pack.extend(stored(&base));
    pack.extend(header(7, delta.len()));
    pack.extend((0..20).map(|i| u8::from_str_radix(&base_id[2 * i..2 * i + 2], 16).unwrap()));
    pack.extend(stored(&delta));
    let sum = Command::new("sha1sum")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write as _;
            child.stdin.take().unwrap().write_all(&pack)?;
            child.wait_with_output()
        })
        .unwrap();
    let sum = String::from_utf8_lossy(&sum.stdout);
    let sum: String = sum.chars().take(40).collect();
    pack.extend((0..20).map(|i| u8::from_str_radix(&sum[2 * i..2 * i + 2], 16).unwrap()));
    (pack, base_id)
}

/// A commit on the request's own branch, in the box's repository, whose tree names a delta that expands into `result_mib` mebibytes.
fn plant_delta_bomb(rig: &Rig, result_mib: usize) {
    let (pack, base_id) = delta_bomb_pack(rig, result_mib);
    let made = plumbing(rig, &["index-pack", "--stdin"], &pack);
    let idx = rig.tree.repository().path().join(format!(
        "objects/pack/pack-{}.idx",
        made.trim_start_matches("pack\t")
    ));
    let listed = plumbing(rig, &["verify-pack", "-v", &idx.display().to_string()], b"");
    let bomb = listed
        .lines()
        .filter_map(|l| l.split(' ').next())
        .find(|id| id.len() == 40 && *id != base_id)
        .expect("the pack holds the delta")
        .to_owned();
    let tree = plumbing(
        rig,
        &["mktree"],
        format!("100644 blob {base_id}\tbase\n100644 blob {bomb}\tbomb\n").as_bytes(),
    );
    let parent = plumbing(rig, &["rev-parse", "refs/heads/ctxloom/swift-otter"], b"");
    let commit = plumbing(
        rig,
        &["commit-tree", &tree, "-p", &parent, "-m", "bomb"],
        b"",
    );
    plumbing(
        rig,
        &["update-ref", "refs/heads/ctxloom/swift-otter", &commit],
        b"",
    );
}

/// A delta that a few kilobytes hold and that git expands into hundreds of megabytes is ended by the hold on the memory of the git that
/// reads it: the bring-in is refused in words that say memory, the project has nothing of it, and the repository stays.
#[test]
fn a_delta_that_expands_into_far_more_than_the_hold_is_refused_in_words_and_leaves_nothing() {
    let rig = rig(&[]);
    plant_delta_bomb(&rig, 300);
    let before = rig.project_state();
    let tip = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring_with(Limits {
        memory: 160 << 20,
        ..Limits::default()
    });
    let why = brought.stays.clone().unwrap_or_default();
    assert!(why.contains("memory") && why.contains("MiB"), "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
    assert_eq!(rig.project_state(), before);
    assert!(
        rig.tree.repository().exists(&rig.w.fs),
        "the repository stays"
    );
}

/// What an honest commit needs is below the hold that the bring-in has by itself: the same size of data, as an ordinary blob, comes in.
#[test]
fn an_honest_big_file_is_brought_in_under_the_hold_it_has_by_itself() {
    let rig = rig(&[]);
    let blob = plumbing(
        &rig,
        &["hash-object", "-w", "--stdin"],
        &vec![0u8; 200 << 20],
    );
    let tree = plumbing(
        &rig,
        &["mktree"],
        format!("100644 blob {blob}\tbig\n").as_bytes(),
    );
    let parent = plumbing(&rig, &["rev-parse", "refs/heads/ctxloom/swift-otter"], b"");
    let commit = plumbing(
        &rig,
        &["commit-tree", &tree, "-p", &parent, "-m", "big"],
        b"",
    );
    plumbing(
        &rig,
        &["update-ref", "refs/heads/ctxloom/swift-otter", &commit],
        b"",
    );
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), commit);
}

// The attacks, on real podman: what an agent plants in its own repository is read by a real second box, and by git outside never.

/// A rig whose second box is a real one, if the test has its images.
fn real_rig(init: &[&str]) -> Option<(PathBuf, Rig)> {
    let images = std::env::var_os("NEXT_REAL_CONTAINERS_HOME").map(PathBuf::from)?;
    let runtime = real_runtime(&images)?;
    let mut rig = rig(init);
    rig.real = Some(runtime);
    Some((images, rig))
}

/// A hook, a program for the file system's monitor, an alias for `bundle`, a link where the logs go and a link for a branch, all made
/// by an agent in its repository next to a commit: the commit comes in, nothing of the agent's choice ran outside, and what the links
/// name is as it was.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_what_the_agent_planted_in_its_repository_runs_nothing_outside_and_its_commit_comes_in() {
    let Some((images, rig)) = real_rig(&[]) else {
        return;
    };
    rig.commit("c1");
    let marker = rig.w.root.path().join("marker");
    let victim = rig.w.root.path().join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("swift-otter"), "precious\n").unwrap();
    std::fs::write(rig.w.root.path().join("victim-file"), "precious\n").unwrap();
    let repository = rig.tree.repository().path();
    let touch = format!("touch {}", marker.display());
    rig.w.put(
        &repository.join("hooks/reference-transaction"),
        &format!("#!/bin/sh\n{touch}\n"),
    );
    for (key, value) in [
        ("core.fsmonitor", touch.clone()),
        ("alias.bundle", format!("!{touch}")),
        (
            "core.hooksPath",
            repository.join("hooks").display().to_string(),
        ),
        ("uploadpack.packObjectsHook", touch.clone()),
        ("core.sshCommand", touch.clone()),
    ] {
        plumbing(&rig, &["config", key, &value], b"");
    }
    let logs = repository.join("logs/refs/heads/ctxloom");
    std::fs::create_dir_all(logs.parent().unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&logs);
    std::os::unix::fs::symlink(&victim, &logs).unwrap();
    std::os::unix::fs::symlink(
        rig.w.root.path().join("victim-file"),
        repository.join("refs/heads/linked"),
    )
    .unwrap();
    let brought = rig.bring_as("leaf-real-b");
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"])
    );
    assert!(!marker.exists(), "a program of the agent's ran outside");
    assert_eq!(
        std::fs::read_to_string(victim.join("swift-otter")).unwrap(),
        "precious\n"
    );
    assert_eq!(real_boxes_left(&images, "leaf-real-b"), "");
}

/// A directory that cannot be read, in the repository: the second box skips what it cannot read and brings what it can, and the
/// repository goes all the same, its rights given back; nothing is left running.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_a_directory_that_cannot_be_read_keeps_the_repository_and_leaves_no_box() {
    use std::os::unix::fs::PermissionsExt as _;
    let Some((images, rig)) = real_rig(&[]) else {
        return;
    };
    rig.commit("c1");
    let secret = rig.tree.repository().path().join("refs/heads/secret");
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
    let site = rig.site();
    let tip = rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"]);
    let brought = Bring {
        fs: &rig.w.fs,
        git: &rig.w.git,
        runtime: rig.real.as_deref().unwrap(),
        image: REAL_IMAGE,
        owner: "leaf-real-c",
        site: &site,
        repository: rig.tree.repository(),
        folder: rig.tree.folder(),
        branch: rig.tree.branch(),
        base: rig.tree.base(),
        limits: Limits::default(),
    }
    .bring_and_settle();
    let _ = std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o755));
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        tip,
        "what it could read came in"
    );
    // The rights were given back and the repository went.
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(!rig.tree.repository().dir().exists());
    assert_eq!(real_boxes_left(&images, "leaf-real-c"), "");
}

/// A pipe where `alternates` is: whoever reads it waits. The second box does, and is ended by its name at its time; nothing outside
/// reads it; no box is left.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_a_pipe_in_place_of_alternates_hangs_the_second_box_which_is_ended_by_its_name() {
    let Some((images, rig)) = real_rig(&[]) else {
        return;
    };
    rig.commit("c1");
    let alternates = rig.tree.repository().path().join("objects/info/alternates");
    std::fs::remove_file(&alternates).unwrap();
    assert!(Command::new("mkfifo")
        .arg(&alternates)
        .status()
        .unwrap()
        .success());
    let state = rig.project_state();
    let began = std::time::Instant::now();
    let brought = rig.bring_as_with(
        "leaf-real-d",
        Limits {
            second_box: Duration::from_secs(4),
            ..Limits::default()
        },
    );
    assert!(
        brought.stays.as_deref().is_some_and(|s| s.contains("time")),
        "{brought:?}"
    );
    assert!(began.elapsed() < Duration::from_secs(60));
    assert_eq!(rig.project_state(), state);
    assert_eq!(real_boxes_left(&images, "leaf-real-d"), "");
}

/// `objects/pack` as a link to a directory of the person's: the second box does not have that directory, and the person's is as it was;
/// what the agent committed comes in all the same.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_a_link_for_objects_pack_reaches_nothing_of_the_persons() {
    let Some((images, rig)) = real_rig(&[]) else {
        return;
    };
    rig.commit("c1");
    let victim = rig.w.root.path().join("persons-packs");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("keep"), "precious\n").unwrap();
    let pack = rig.tree.repository().path().join("objects/pack");
    let _ = std::fs::remove_dir_all(&pack);
    std::os::unix::fs::symlink(&victim, &pack).unwrap();
    let brought = rig.bring_as("leaf-real-e");
    assert_eq!(
        std::fs::read_to_string(victim.join("keep")).unwrap(),
        "precious\n"
    );
    assert_eq!(std::fs::read_dir(&victim).unwrap().count(), 1);
    // The commit is a loose object, so it is found; or the bring-in is refused. Either way nothing of the person's was reached.
    assert!(
        brought.stays.is_none() || brought.stays.as_deref().is_some_and(|s| !s.is_empty()),
        "{brought:?}"
    );
    assert_eq!(real_boxes_left(&images, "leaf-real-e"), "");
}

/// The rows that git refuses, through a real second box: the second box makes the bundle of what was planted, and git outside refuses
/// it; the project has nothing of it.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_the_rows_that_git_refuses_are_refused_through_a_real_second_box() {
    let rows: [(&str, Vec<Entry>, &str); 3] = [
        (".git", vec![Entry("100644", ".git", b"x")], "hasDot"),
        ("..", vec![Entry("40000", "..", b"")], "hasDotdot"),
        (
            ".gitmodules as a link",
            vec![Entry("120000", ".gitmodules", b"/etc/passwd")],
            "gitmodulesSymlink",
        ),
    ];
    for (row, entries, word) in rows {
        let Some((images, rig)) = real_rig(&[]) else {
            return;
        };
        plant(&rig, &entries);
        let before = rig.project_state();
        let brought = rig.bring_as(&format!("leaf-real-f{}", row.len()));
        let why = brought.stays.clone().unwrap_or_default();
        assert!(
            why.contains("git refused") && why.contains(word),
            "{row}: {brought:?}"
        );
        assert_eq!(rig.project_state(), before, "{row}");
        assert_eq!(
            real_boxes_left(&images, &format!("leaf-real-f{}", row.len())),
            "",
            "{row}"
        );
    }
}

/// The image of the request is gone: the bring-in is refused with the runtime's words, nothing changes, and with the image there again
/// the same repository is brought in.
#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_an_image_that_is_gone_keeps_the_repository_until_it_is_there_again() {
    let Some((images, rig)) = real_rig(&[]) else {
        return;
    };
    rig.commit("c1");
    let site = rig.site();
    let with = |image: &str| {
        Bring {
            fs: &rig.w.fs,
            git: &rig.w.git,
            runtime: rig.real.as_deref().unwrap(),
            image,
            owner: "leaf-real-g",
            site: &site,
            repository: rig.tree.repository(),
            folder: rig.tree.folder(),
            branch: rig.tree.branch(),
            base: rig.tree.base(),
            limits: Limits::default(),
        }
        .bring_and_settle()
    };
    let state = rig.project_state();
    let gone = with("localhost/ctxloom-next-base:gone");
    assert!(gone.stays.is_some(), "{gone:?}");
    assert_eq!(rig.project_state(), state);
    assert!(rig.tree.repository().path().exists());
    let again = with(REAL_IMAGE);
    assert_eq!(again.stays, None, "{again:?}");
    assert!(
        !rig.tree.repository().dir().exists(),
        "the repository has gone"
    );
    assert_eq!(real_boxes_left(&images, "leaf-real-g"), "");
}

// ---- the mends after the third outside read

/// A second request in the same project, as a tree of its own: the worker's name, the tree, and what it commits inside.
struct Other {
    tree: OneOffTree,
    site: tree_ports::WorkerSite,
}

impl Rig {
    fn bring_other(&self, other: &Other, owner: &str) -> Brought {
        Bring {
            fs: &self.w.fs,
            git: &self.w.git,
            runtime: &*self.fake,
            image: "sha256:image",
            owner,
            site: &other.site,
            repository: other.tree.repository(),
            folder: other.tree.folder(),
            branch: other.tree.branch(),
            base: other.tree.base(),
            limits: Limits::default(),
        }
        .run()
    }
}

impl Other {
    fn inside(&self, rig: &Rig, args: &[&str]) -> String {
        rig.w.inside(&self.tree, args)
    }

    /// A branch `fix` with a commit of `what`, and two stash entries, in its repository.
    fn work(&self, rig: &Rig, what: &str) {
        self.inside(rig, &["branch", "fix", "main"]);
        self.inside(rig, &["switch", "-q", "fix"]);
        rig.w
            .put(&self.tree.folder().join(format!("{what}.txt")), what);
        self.inside(rig, &["add", "-A"]);
        self.inside(rig, &["commit", "-q", "-m", what]);
        for n in 1..=2 {
            rig.w.put(
                &self.tree.folder().join(format!("{what}-stash{n}.txt")),
                what,
            );
            self.inside(rig, &["add", "-A"]);
            self.inside(rig, &["stash", "-q"]);
        }
        self.inside(rig, &["switch", "-q", self.tree.branch()]);
    }
}

fn subjects(rig: &Rig, prefix: &str) -> Vec<String> {
    rig.project_git(&[
        "branch",
        "--list",
        &format!("{prefix}*"),
        "--format=%(refname:short)",
    ])
    .lines()
    .map(|b| rig.project_git(&["log", "-1", "--format=%s", b]))
    .collect()
}

/// Two requests that end together, each with a branch `fix` and two stash entries, take nothing of each other's, and a ref that another
/// request's bring-in left mid-way is neither taken nor deleted.
#[test]
fn two_requests_that_end_together_each_bring_in_their_own_and_nothing_of_the_others() {
    let rig = rig(&[]);
    let one = Other {
        tree: OneOffTree::make(
            &rig.w.trees,
            &rig.w.fs,
            &rig.w.git,
            &tree_ports::WorkerSite {
                worker: "calm-heron".to_owned(),
                ..rig.site()
            },
        )
        .unwrap(),
        site: tree_ports::WorkerSite {
            worker: "calm-heron".to_owned(),
            ..rig.site()
        },
    };
    let mine = Other {
        tree: OneOffTree::make(
            &rig.w.trees,
            &rig.w.fs,
            &rig.w.git,
            &tree_ports::WorkerSite {
                worker: "brisk-moth".to_owned(),
                ..rig.site()
            },
        )
        .unwrap(),
        site: tree_ports::WorkerSite {
            worker: "brisk-moth".to_owned(),
            ..rig.site()
        },
    };
    one.work(&rig, "aaa");
    mine.work(&rig, "bbb");
    let main = rig.project_git(&["rev-parse", "main"]);
    rig.project_git(&["update-ref", "refs/ctxloom/theirs/heads/foreign", &main]);
    let (first, second) = std::thread::scope(|s| {
        let a = s.spawn(|| rig.bring_other(&one, "oa"));
        let b = s.spawn(|| rig.bring_other(&mine, "ob"));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!(first.stays, None, "{first:?}");
    assert_eq!(second.stays, None, "{second:?}");
    let mut a = subjects(&rig, "ctxloom/calm-heron-");
    let mut b = subjects(&rig, "ctxloom/brisk-moth-");
    a.sort();
    b.sort();
    // The branch and the two stash entries each (a stash entry's subject is git's own words, and holds the commit's).
    assert_eq!(a.len(), 3, "{a:?}");
    assert_eq!(b.len(), 3, "{b:?}");
    assert!(a.iter().all(|s| !s.contains("bbb")), "{a:?}");
    assert!(b.iter().all(|s| !s.contains("aaa")), "{b:?}");
    // The ref of another is as it was; what ours made is gone.
    assert_eq!(
        rig.project_git(&[
            "for-each-ref",
            "--format=%(refname)",
            "refs/ctxloom/theirs/"
        ]),
        "refs/ctxloom/theirs/heads/foreign"
    );
    assert_eq!(
        rig.project_git(&["branch", "--list", "ctxloom/*foreign*"]),
        ""
    );
}

/// Every stash entry comes along, numbered, oldest first; a branch that points at an annotated tag is brought as the commit it peels to;
/// one that points at no commit is named and skipped, and does not block the ones after it.
#[test]
fn every_stash_entry_comes_oldest_first_and_a_branch_on_a_tag_or_a_tree_blocks_none() {
    let rig = rig(&[]);
    rig.commit("c1");
    for n in 1..=3 {
        rig.w.put(
            &rig.tree.folder().join(format!("s{n}.txt")),
            &format!("s{n}"),
        );
        rig.inside(&["add", "-A"]);
        rig.inside(&["stash", "-q"]);
    }
    rig.inside(&["tag", "-a", "-m", "note", "annotated", "main"]);
    let tag = rig.inside(&["rev-parse", "annotated"]);
    let tree_id = rig.inside(&["rev-parse", "main^{tree}"]);
    let heads = rig.tree.repository().path().join("refs/heads");
    rig.w.put(&heads.join("aaa-on-a-tag"), &format!("{tag}\n"));
    rig.w
        .put(&heads.join("bbb-on-a-tree"), &format!("{tree_id}\n"));
    rig.inside(&["branch", "zzz-last", "main"]);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    let said = said(&brought);
    assert!(
        said.contains("bbb-on-a-tree") && said.contains("skipped"),
        "{said}"
    );
    let branches = rig.project_git(&[
        "branch",
        "--list",
        "ctxloom/swift-otter-*",
        "--format=%(refname:short)",
    ]);
    // A tag's commit (main) is nothing new: the branch on it and the last branch carry nothing beyond the project's own, so only the
    // stash entries, in the order that they were made, are new.
    let stashed: Vec<String> = branches
        .lines()
        .map(|b| rig.project_git(&["show", "--stat", "--format=%s", b]))
        .filter(|t| t.contains("s1.txt") || t.contains("s2.txt") || t.contains("s3.txt"))
        .collect();
    assert_eq!(stashed.len(), 3, "{branches}\n{said}");
    for (n, text) in stashed.iter().enumerate() {
        assert!(text.contains(&format!("s{}.txt", n + 1)), "{n}: {text}");
    }
}

/// More than a hundred other branches: a hundred come, the rest is not deleted, the repository stays and says so.
#[test]
fn more_than_a_hundred_other_branches_keep_the_repository_and_say_so() {
    let rig = rig(&[]);
    rig.commit("c1");
    // Each has a commit of its own, so that each is new.
    for n in 0..103 {
        rig.inside(&["switch", "-q", "-c", &format!("many-{n:03}"), "main"]);
        rig.commit(&format!("f{n}"));
    }
    let brought = rig.bring();
    let why = brought.stays.clone().unwrap_or_default();
    assert!(
        why.contains("not brought in") || why.contains("more"),
        "{brought:?}"
    );
    // The next start goes on where this one stopped: a branch that is in does not count, so the three that are left come, and it ends.
    let again = rig.bring();
    assert_eq!(again.stays, None, "{again:?}");
    let numbered = rig.project_git(&[
        "for-each-ref",
        "--format=%(refname)",
        "refs/heads/ctxloom/swift-otter-*",
    ]);
    assert_eq!(numbered.lines().count(), 103, "each of them once");
}

/// A tree of three objects that holds a billion paths (each of a thousand entries names the same tree below it): what `read-tree` would
/// spread over the disk and the memory. It is counted in the quarantine, with a limit, before the branch is moved.
fn bomb(rig: &Rig) {
    let id_bytes = |id: &str| -> Vec<u8> {
        (0..id.len() / 2)
            .map(|i| u8::from_str_radix(&id[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let blob = plumbing(rig, &["hash-object", "-w", "--stdin"], b"x");
    let mut below = blob;
    let mut mode = "100644";
    for level in 0..3 {
        let mut tree = Vec::new();
        for n in 0..1000 {
            tree.extend(format!("{mode} e{n:04}\0").into_bytes());
            tree.extend(id_bytes(&below));
        }
        below = plumbing(
            rig,
            &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
            &tree,
        );
        mode = "40000";
        let _ = level;
    }
    let parent = plumbing(rig, &["rev-parse", "refs/heads/ctxloom/swift-otter"], b"");
    let commit = plumbing(
        rig,
        &["commit-tree", &below, "-p", &parent, "-m", "bomb"],
        b"",
    );
    plumbing(
        rig,
        &["update-ref", "refs/heads/ctxloom/swift-otter", &commit],
        b"",
    );
}

/// A tree that holds far more paths than it weighs is refused in the quarantine: the branch does not move, the project has nothing of
/// it, the tree outside is not read into, and the repository stays.
#[test]
fn a_tree_that_holds_a_billion_paths_is_refused_before_the_branch_moves() {
    let rig = rig(&[]);
    bomb(&rig);
    let before = rig.project_state();
    let tip = rig.branch_tip("ctxloom/swift-otter");
    let started = std::time::Instant::now();
    let brought = rig.bring_with(Limits {
        tree_within: Duration::from_secs(3),
        ..Limits::default()
    });
    let why = brought.stays.clone().unwrap_or_default();
    assert!(
        why.contains("paths") && why.contains("repository"),
        "{brought:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
    assert_eq!(rig.project_state(), before);
}

/// A project whose base commit already holds forty thousand paths: two levels of a tree, each of two hundred entries, the lower one shared.
fn big_project(w: &World) -> PathBuf {
    let project = w.project(&[]);
    let id_bytes = |id: &str| -> Vec<u8> {
        (0..id.len() / 2)
            .map(|i| u8::from_str_radix(&id[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let hash = |args: &[&str], stdin: &[u8]| -> String {
        let ran = w
            .git
            .run(&Invocation {
                stdin: Some(stdin),
                ..Invocation::new(Some(&project), args)
            })
            .unwrap();
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    let blob = hash(&["hash-object", "-w", "--stdin"], b"x");
    let entries = |mode: &str, prefix: &str, id: &str| -> Vec<u8> {
        let mut tree = Vec::new();
        for n in 0..200 {
            tree.extend(format!("{mode} {prefix}{n:04}\0").into_bytes());
            tree.extend(id_bytes(id));
        }
        tree
    };
    let lower = hash(
        &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
        &entries("100644", "e", &blob),
    );
    let top = hash(
        &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
        &entries("40000", "d", &lower),
    );
    let parent = w.run(&project, &["rev-parse", "main"]);
    let commit = w.run(
        &project,
        &["commit-tree", &top, "-p", &parent, "-m", "big base"],
    );
    w.run(&project, &["update-ref", "refs/heads/main", &commit]);
    w.run(&project, &["read-tree", "HEAD"]);
    project
}

/// What the limit on the paths of a tree is measured against: the base of the request has forty thousand paths of its own, and a commit
/// that adds one file is no bomb, though its tree lists more than the small margin that the test gives.
#[test]
fn a_project_whose_base_is_big_has_the_agents_commit_counted_above_the_base() {
    let w = world();
    let project = big_project(&w);
    let tree = w.make(&project);
    let fake = Arc::new(FakeRuntime::new(Runtime::Podman));
    let says: Overrides = Arc::default();
    host_second_box(&fake, w.root.path().join("scratch"), says);
    let rig = Rig {
        w,
        project,
        tree,
        fake,
        says: Arc::default(),
        real: None,
    };
    rig.commit("one-more");
    let brought = rig.bring_with(Limits {
        tree_margin: 4096,
        ..Limits::default()
    });
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.project_git(&["rev-list", "--count", "main..ctxloom/swift-otter"]),
        "1"
    );
}

/// A git older than 2.45 does not know `--ref-format`: the repositories of the request and of the bring-in are made with the files format
/// by the variable that every git reads or ignores, in the making, in the quarantine and in the second box.
#[test]
fn a_git_that_knows_no_ref_format_option_makes_the_repositories_and_brings_the_commits_in() {
    let (w, old) = crate::container::test_world::world_with_old_git();
    let project = w.project(&[]);
    let tree = w.make(&project);
    let fake = Arc::new(FakeRuntime::new(Runtime::Podman));
    crate::container::test_world::host_second_box_on(
        &fake,
        w.root.path().join("scratch"),
        Arc::default(),
        format!("{}:/usr/bin:/bin", old.path().display()),
    );
    let rig = Rig {
        w,
        project,
        tree,
        fake,
        says: Arc::default(),
        real: None,
    };
    rig.commit("c1");
    rig.w.put(&rig.tree.folder().join("stashed"), "s\n");
    rig.inside(&["add", "stashed"]);
    rig.inside(&["stash", "-q"]);
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        rig.project_git(&["rev-list", "--count", "main..ctxloom/swift-otter"]),
        "1"
    );
    assert!(said(&brought).contains("its stash entry 1"), "{brought:?}");
}

/// Her commits on top of the agent's tip, after all of its work is in, are no divergence: the agent committed nothing new, and no branch
/// is numbered beside hers. A second look with her commits there says nothing either.
#[test]
fn her_commits_on_top_of_the_agents_tip_make_no_numbered_branch() {
    let rig = rig(&[]);
    rig.commit("agent");
    let first = rig.bring();
    assert_eq!(first.stays, None, "{first:?}");
    rig.w.put(&rig.tree.folder().join("hers.txt"), "hers");
    rig.w.run(rig.tree.folder(), &["add", "hers.txt"]);
    rig.w
        .run(rig.tree.folder(), &["commit", "-q", "-m", "hers"]);
    let hers = rig.branch_tip("ctxloom/swift-otter");
    for _ in 0..2 {
        let again = rig.bring();
        assert_eq!(again.stays, None, "{again:?}");
        assert!(again.lines.is_empty(), "{again:?}");
        assert_eq!(rig.branch_tip("ctxloom/swift-otter"), hers, "hers stays");
        assert_eq!(
            rig.project_git(&["branch", "--list", "ctxloom/swift-otter-*"]),
            "",
            "no branch beside hers"
        );
    }
}

/// A stash whose log the agent took away (or made to name something else) still comes along: the ref itself is the newest entry, when
/// the log does not name it.
#[test]
fn a_stash_whose_log_is_gone_or_does_not_name_it_still_comes_along() {
    for cut in ["gone", "empty"] {
        let rig = rig(&[]);
        rig.commit("c1");
        rig.w.put(&rig.tree.folder().join("stashed"), "s\n");
        rig.inside(&["add", "stashed"]);
        rig.inside(&["stash", "-q"]);
        let log = rig.tree.repository().path().join("logs/refs/stash");
        assert!(log.exists(), "git keeps a log of the stash");
        if cut == "gone" {
            std::fs::remove_file(&log).unwrap();
        } else {
            std::fs::write(&log, "").unwrap();
        }
        let brought = rig.bring();
        assert_eq!(brought.stays, None, "{cut}: {brought:?}");
        assert!(
            said(&brought).contains("its stash entry 1"),
            "{cut}: {brought:?}"
        );
        let subjects = subjects(&rig, "ctxloom/swift-otter-");
        assert!(
            subjects.iter().any(|s| s.starts_with("WIP on")),
            "{cut}: the stash commit is a branch: {subjects:?}"
        );
    }
}

/// A tree of an ordinary size is counted and passes.
#[test]
fn an_ordinary_tree_passes_the_count() {
    let rig = rig(&[]);
    for n in 0..50 {
        rig.commit(&format!("f{n}"));
    }
    assert_eq!(rig.bring().stays, None);
}

/// An `index.lock` that an earlier bring-in of ours left (the mark that it was moving is there) is removed and said; one that may be the
/// person's git is not removed, and the branch is not moved.
#[test]
fn an_index_lock_of_ours_is_removed_and_one_that_may_be_hers_is_said_and_left() {
    let rig = rig(&[]);
    rig.commit("c1");
    let lock = std::path::PathBuf::from(rig.w.run(
        rig.tree.folder(),
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index.lock",
        ],
    ));
    // Hers: no mark.
    rig.w.put(&lock, "");
    let tip = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring();
    assert!(
        brought
            .stays
            .as_deref()
            .is_some_and(|s| s.contains("index.lock")),
        "{brought:?}"
    );
    assert!(lock.exists(), "hers is not removed");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
    // Ours: the mark is there, and the lock came after it.
    rig.w.put(&rig.tree.repository().dir().join("moving"), "");
    rig.w.put(&lock, "");
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(said(&brought).contains("index.lock"), "{brought:?}");
    assert!(!lock.exists());
    assert_ne!(rig.branch_tip("ctxloom/swift-otter"), tip);
}

/// A lock of the index is taken for ours only if it was made as our killed bring-in would have made it: after the word that it was moving
/// and soon after it. One that is older than the word, or much later (her git began after ours ended), is hers: it is said and left,
/// and nothing is moved.
#[test]
fn an_index_lock_that_our_bring_in_did_not_make_is_never_taken_for_ours() {
    use std::time::{Duration, SystemTime};
    let set_time = |path: &std::path::Path, at: SystemTime| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    };
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    // (when the lock was made, relative to the word; whether it is ours)
    for (after, ours) in [
        (Some(Duration::from_secs(1)), true),
        (Some(Duration::from_secs(1800)), false),
        (None, false),
    ] {
        let rig = rig(&[]);
        rig.commit("c1");
        let lock = std::path::PathBuf::from(rig.w.run(
            rig.tree.folder(),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "index.lock",
            ],
        ));
        let mark = rig.tree.repository().dir().join("moving");
        rig.w.put(&mark, "");
        set_time(&mark, hour_ago);
        rig.w.put(&lock, "");
        set_time(
            &lock,
            after.map_or(hour_ago - Duration::from_secs(300), |d| hour_ago + d),
        );
        let tip = rig.branch_tip("ctxloom/swift-otter");
        let brought = rig.bring();
        if ours {
            assert_eq!(brought.stays, None, "{brought:?}");
            assert!(!lock.exists());
        } else {
            assert!(
                brought
                    .stays
                    .as_deref()
                    .is_some_and(|s| s.contains("index.lock")),
                "{after:?}: {brought:?}"
            );
            assert!(lock.exists(), "{after:?}: hers is not removed");
            assert_eq!(rig.branch_tip("ctxloom/swift-otter"), tip);
        }
    }
}

/// The person committed on the agent's branch while the box worked: hers stays where it is, the agent's work comes in beside it as a
/// numbered branch, the command says so, and a bring-in made again does not make it twice.
#[test]
fn the_persons_commits_on_the_agents_branch_are_kept_and_the_agents_work_comes_in_beside_them() {
    let rig = rig(&[]);
    rig.commit("agent");
    rig.w.put(&rig.tree.folder().join("hers.txt"), "hers");
    rig.w.run(rig.tree.folder(), &["add", "hers.txt"]);
    rig.w
        .run(rig.tree.folder(), &["commit", "-q", "-m", "hers"]);
    let hers = rig.branch_tip("ctxloom/swift-otter");
    let brought = rig.bring();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(rig.branch_tip("ctxloom/swift-otter"), hers, "hers stays");
    assert_eq!(
        rig.project_git(&["log", "-1", "--format=%s", "ctxloom/swift-otter-2"]),
        "agent"
    );
    let text = said(&brought);
    assert!(
        text.contains("hers") && text.contains("swift-otter-2"),
        "{text}"
    );
    let again = rig.bring();
    assert_eq!(again.stays, None, "{again:?}");
    assert_eq!(
        rig.project_git(&["branch", "--list", "ctxloom/swift-otter-*"])
            .lines()
            .count(),
        1
    );
}

/// A shallow project (depth 1), from the making of the repository to the bring-in: the quarantine knows the project's shallow list, so
/// that the check does not look for history that the project never had.
#[test]
fn a_shallow_project_has_its_agents_commits_brought_in() {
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
    let fake = Arc::new(FakeRuntime::new(Runtime::Podman));
    host_second_box(&fake, w.root.path().join("scratch"), Arc::default());
    w.put(&tree.folder().join("c.txt"), "c");
    w.inside(&tree, &["add", "c.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "inside"]);
    let site = w.site(&project);
    let brought = Bring {
        fs: &w.fs,
        git: &w.git,
        runtime: &*fake,
        image: "sha256:image",
        owner: "o1",
        site: &site,
        repository: tree.repository(),
        folder: tree.folder(),
        branch: tree.branch(),
        base: tree.base(),
        limits: Limits::default(),
    }
    .run();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        w.run(
            &project,
            &["log", "-1", "--format=%s", "ctxloom/swift-otter"]
        ),
        "inside"
    );
    assert_eq!(w.run(&project, &["fsck", "--no-dangling"]), "");
}

impl Rig {
    /// The whole of what the end does: the bring-in and the repository's going, under the lock.
    fn settle_all(&self) -> Brought {
        let site = self.site();
        Bring {
            fs: &self.w.fs,
            git: &self.w.git,
            runtime: &*self.fake,
            image: "sha256:image",
            owner: "o1",
            site: &site,
            repository: self.tree.repository(),
            folder: self.tree.folder(),
            branch: self.tree.branch(),
            base: self.tree.base(),
            limits: Limits::default(),
        }
        .bring_and_settle()
    }
}

/// A directory whose rights were taken away does not keep the repository: the rights are given back, without following a link, and it
/// goes; a link in it is taken away as a link.
#[test]
fn a_directory_whose_rights_were_taken_away_goes_with_the_repository_and_a_link_is_not_followed() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig(&[]);
    rig.commit("c1");
    let secret = rig.tree.repository().path().join("refs/heads/secret");
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("x"), "y").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
    let victim = rig.w.root.path().join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("keep"), "keep").unwrap();
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o500)).unwrap();
    std::os::unix::fs::symlink(&victim, rig.tree.repository().path().join("logs-link")).unwrap();
    let brought = rig.settle_all();
    let victim_mode = std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(!rig.tree.repository().dir().exists(), "{brought:?}");
    assert_eq!(victim_mode, 0o500, "the link was not followed");
    assert!(victim.join("keep").exists());
}

/// A directory that the agent made so deep that no path names it (beyond what the system takes in a path) goes with the repository too:
/// it is taken away by steps from an open directory, not by its name.
#[test]
fn a_directory_too_deep_for_any_path_goes_with_the_repository() {
    let rig = rig(&[]);
    rig.commit("c1");
    // The shell's own `cd` keeps a path and gives up beyond the limit; Python's steps one directory at a time.
    let made = std::process::Command::new("python3")
        .args([
            "-I",
            "-c",
            "import os, sys\nos.chdir(sys.argv[1])\nfor _ in range(6000):\n    os.mkdir('d'); os.chdir('d')\nopen('file', 'w').write('deep')",
        ])
        .arg(rig.tree.repository().path().join("refs"))
        .status()
        .unwrap();
    assert!(made.success());
    let tip = rig.inside(&["rev-parse", "refs/heads/ctxloom/swift-otter"]);
    // A taking away that holds a directory open for each level needs as many files as the tree is deep: a process has few by default
    // (this test is a process of its own under nextest).
    let limit = libc::rlimit {
        rlim_cur: 256,
        rlim_max: 256,
    };
    assert_eq!(
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) },
        0
    );
    let brought = rig.settle_all();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(
        !rig.tree.repository().dir().exists(),
        "the repository is gone: {brought:?}"
    );
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        tip,
        "and its work is in"
    );
}

/// A taking away that was ended halfway leaves a repository that is no repository (its work is in the project already): the next start
/// only takes it away, it does not read it with a second box again, and it does not say that its work could not be brought in.
#[test]
fn a_repository_that_was_half_taken_away_is_only_taken_away_at_the_next_start() {
    let rig = rig(&[]);
    rig.commit("c1");
    let first = rig.bring();
    assert_eq!(first.stays, None, "{first:?}");
    let streams = rig.fake.state().streams.len();
    // What a start that was ended in the middle of the taking away leaves: a repository without its head, and the word that it is
    // being taken away.
    let repository = rig.tree.repository().path();
    std::fs::remove_file(repository.join("HEAD")).unwrap();
    let boxes = rig.tree.repository().dir().parent().unwrap().to_path_buf();
    std::fs::write(boxes.join("swift-otter.delete-only"), "").unwrap();
    let brought = rig.settle_all();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert!(brought.lines.is_empty(), "{brought:?}");
    assert_eq!(
        rig.fake.state().streams.len(),
        streams,
        "no second box reads what is half gone"
    );
    assert!(!rig.tree.repository().dir().exists());
    assert!(!boxes.join("swift-otter.delete-only").exists());
}

/// When the work is in and only the deleting failed, the command says that, names the directory, does not say that the work is not in,
/// and keeps the record so that the next start tries the deleting again.
#[test]
fn work_that_is_in_and_a_deleting_that_failed_is_said_as_that_and_tried_again_at_the_next_start() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig(&[]);
    rig.commit("c1");
    rig.tree
        .repository()
        .write_record(&rig.w.fs, &rig.tree.record("o1", "sha256:image"))
        .unwrap();
    let boxes = rig.tree.repository().dir().parent().unwrap().to_path_buf();
    std::fs::set_permissions(&boxes, std::fs::Permissions::from_mode(0o555)).unwrap();
    let brought = rig.settle_all();
    std::fs::set_permissions(&boxes, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(brought.stays, None, "the work is in: {brought:?}");
    let text = said(&brought);
    assert!(
        text.contains("is in the project")
            && text.contains(&rig.tree.repository().dir().display().to_string()),
        "{text}"
    );
    assert!(rig.tree.repository().dir().join("record.json").exists());
    assert_eq!(
        rig.branch_tip("ctxloom/swift-otter"),
        rig.inside_branch_tip_is_in_project()
    );
    // The next start tries the deleting again, and it goes.
    let again = rig.settle_all();
    assert_eq!(again.stays, None, "{again:?}");
    assert!(!rig.tree.repository().dir().exists());
}

impl Rig {
    /// The tip of the request's branch as the project has it now (for a test that the work stays where it came in).
    fn inside_branch_tip_is_in_project(&self) -> String {
        self.branch_tip("ctxloom/swift-otter")
    }
}

/// Both new repositories (the box's and the quarantine) are made with files for their refs, whatever the person's own settings say; and
/// a project whose refs are in reftables has its agent's commits brought in, with the refs of the repositories written by ctxloom.
#[test]
fn a_project_with_reftables_and_a_person_who_asks_for_them_still_has_the_agents_commits_brought_in()
{
    let w = crate::container::test_world::world_with_global(Some(
        "[init]\n\tdefaultRefFormat = reftable\n",
    ));
    let project = w.project(&["--ref-format=reftable"]);
    assert_eq!(
        w.run(&project, &["rev-parse", "--show-ref-format"]),
        "reftable"
    );
    let tree = w.make(&project);
    let repository = tree.repository().path();
    assert!(repository.join("packed-refs").exists());
    assert!(
        !repository.join("reftable").exists(),
        "the box's repository has files"
    );
    let fake = Arc::new(FakeRuntime::new(Runtime::Podman));
    host_second_box(&fake, w.root.path().join("scratch"), Arc::default());
    w.put(&tree.folder().join("c.txt"), "c");
    w.inside(&tree, &["add", "c.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "inside"]);
    w.inside(&tree, &["branch", "side"]);
    w.inside(&tree, &["switch", "-q", "side"]);
    w.put(&tree.folder().join("d.txt"), "d");
    w.inside(&tree, &["add", "d.txt"]);
    w.inside(&tree, &["commit", "-q", "-m", "on side"]);
    let site = w.site(&project);
    let brought = Bring {
        fs: &w.fs,
        git: &w.git,
        runtime: &*fake,
        image: "sha256:image",
        owner: "o1",
        site: &site,
        repository: tree.repository(),
        folder: tree.folder(),
        branch: tree.branch(),
        base: tree.base(),
        limits: Limits::default(),
    }
    .run();
    assert_eq!(brought.stays, None, "{brought:?}");
    assert_eq!(
        w.run(
            &project,
            &["log", "-1", "--format=%s", "ctxloom/swift-otter"]
        ),
        "inside"
    );
    assert_eq!(
        w.run(
            &project,
            &["log", "-1", "--format=%s", "ctxloom/swift-otter-2"]
        ),
        "on side"
    );
}
