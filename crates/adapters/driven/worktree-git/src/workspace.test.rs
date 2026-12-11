//! The workspaces adapter, over real git in temporary directories. Ported
//! from Go's `worktree_test.go`, `worktree_integration_test.go`,
//! `worktree_reap_test.go` and j002200_isolation.feature's workspace rows
//! (release/0.7, f36e8dfb21).

use std::path::{Path, PathBuf};
use std::process::Command;

use isolation_ports::{
    session_worktrees, worktrees_root, PlacedFile, Removal, Request, Safety, Standing, Workspaces,
};

use super::{
    branch_of, checkout_name, is_name, nested_under, parse_worktree_list, same_path, sanitize,
    GitWorkspaces, Listed, EXCLUDE_HEADER,
};
use crate::fixtures::{
    canonical, exists, fs, is_dir, link, mkdirs, put, root, runs_scripts, slurp,
};

const PATTERNS: [&str; 5] = [
    ".ctxloom/cache/",
    ".ctxloom/project-id",
    ".claude/",
    ".mcp.json",
    "CLAUDE.md",
];

/// Whether git lists `path` among the project's worktrees, read as the
/// adapter reads the listing: git spells a path its own way (`C:/a/b` on
/// Windows, where the checkout's own is `C:\a\b`), so the two are compared as
/// paths, never as text.
fn registered(project: &Path, path: &str) -> bool {
    parse_worktree_list(&git(project, &["worktree", "list", "--porcelain"]))
        .iter()
        .any(|w| same_path(&*fs(), &w.path, Path::new(path)))
}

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
        .env(
            "PATH",
            crate::fixtures::env().var("PATH").unwrap_or_default(),
        )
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

/// The project's id, which names its checkouts' directory under the home.
const PROJECT_ID: &str = "calm-otter";

/// A ctxloom home and a git-backed project beside it.
struct Fixture {
    _root: file_system::Rooted,
    home: PathBuf,
    project: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let root = root();
        let home = root.root().join("home").join(".ctxloom");
        let project = root.root().join("project");
        mkdirs(&home);
        mkdirs(&project);
        git(&project, &["init", "-q"]);
        put(project.join("README.md"), "hello\n");
        git(&project, &["add", "-A"]);
        git(&project, &["commit", "-q", "-m", "initial"]);
        Fixture {
            _root: root,
            home,
            project,
        }
    }

    fn adapter(&self) -> GitWorkspaces {
        GitWorkspaces::new(
            fs(),
            &self.home,
            PROJECT_ID,
            Some(worktrees_root(&self.home, PROJECT_ID)),
            crate::fixtures::env(),
        )
    }

    /// The session's checkouts directory, under the home.
    fn work_dir(&self, harp: &str) -> PathBuf {
        session_worktrees(&self.home, PROJECT_ID, harp)
    }

    /// The project's sessions directory in the home, where a session's
    /// directory is.
    fn sessions(&self) -> PathBuf {
        self.home.join("projects").join(PROJECT_ID).join("sessions")
    }

    fn request(&self, harp: &str, agent: &str) -> Request {
        Request {
            project_dir: self.project.display().to_string(),
            work_dir: self.work_dir(harp).display().to_string(),
            agent: agent.to_string(),
            artifact_patterns: PATTERNS.iter().map(ToString::to_string).collect(),
        }
    }

    fn prepared(&self, harp: &str, agent: &str) -> isolation_ports::Checkout {
        match self.adapter().prepare(&self.request(harp, agent)) {
            Ok(checkout) => checkout,
            other => panic!("no checkout: {other:?}"),
        }
    }
}

/// An agent id is sanitised into one safe path segment, and an id with nothing usable becomes `agent`.
#[test]
fn an_agent_id_becomes_one_safe_path_segment() {
    assert_eq!(sanitize("member-1"), "member-1");
    assert_eq!(sanitize("a/b c"), "a-b-c");
    assert_eq!(sanitize("--x.."), "x");
    assert_eq!(sanitize(""), "agent");
    assert_eq!(sanitize("///"), "agent");
}

/// A checkout's branch is `ctxloom/<session>/<agent>`, derived from its path alone, so whoever holds the checkout can name the branch without a side table.
#[test]
fn the_branch_derives_from_the_checkouts_session_and_agent() {
    assert_eq!(checkout_name("reviewer"), "reviewer");
    assert_eq!(checkout_name("a/b c"), "a-b-c");
    assert_eq!(
        branch_of("/home/.ctxloom/worktrees/calm-otter/amber-swift-owl/reviewer"),
        "ctxloom/amber-swift-owl/reviewer"
    );
}

/// A worktree run gets a checkout of its own, on its session's branch for its agent, under ctxloom's home and never under the project.
#[test]
fn a_worktree_run_gets_its_own_branch_under_the_ctxloom_home() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let expected = canonical(&f.home)
        .join("projects")
        .join(PROJECT_ID)
        .join("worktrees/amber-quiet-heron/reviewer");
    assert_eq!(Path::new(&checkout.path), expected);
    assert_eq!(checkout.branch, "ctxloom/amber-quiet-heron/reviewer");
    assert!(!checkout.reused);
    assert!(!Path::new(&checkout.path).starts_with(&f.project));
    let branch = git(
        Path::new(&checkout.path),
        &["rev-parse", "--abbrev-ref", "HEAD"],
    );
    assert_eq!(branch.trim(), "ctxloom/amber-quiet-heron/reviewer");
    assert!(exists(Path::new(&checkout.path).join("README.md")));
}

/// Two sessions of the same agent each get their own checkout and branch, since git would refuse the second a branch the first has checked out.
#[test]
fn two_sessions_of_one_agent_get_a_checkout_and_a_branch_each() {
    let f = Fixture::new();
    let one = f.prepared("amber-quiet-heron", "reviewer");
    let two = f.prepared("brisk-copper-moth", "reviewer");
    assert_ne!(one.path, two.path);
    assert_ne!(one.branch, two.branch);
    assert_eq!(two.branch, "ctxloom/brisk-copper-moth/reviewer");
    assert!(!two.reused);
}

/// The checkout's path is canonical, because an engine knows its working directory by the resolved path.
#[test]
fn the_checkout_path_is_the_resolved_one() {
    let f = Fixture::new();
    let linked = f.home.parent().unwrap().join("linked-home");
    link(&f.home, &linked);
    let mut request = f.request("amber-quiet-heron", "reviewer");
    request.work_dir = session_worktrees(&linked, PROJECT_ID, "amber-quiet-heron")
        .display()
        .to_string();
    let Ok(checkout) = f.adapter().prepare(&request) else {
        panic!("no checkout");
    };
    assert_eq!(
        Path::new(&checkout.path),
        canonical(&f.work_dir("amber-quiet-heron").join("reviewer"))
    );
}

/// Two isolated runs share no workspace, and neither lies under the project.
#[test]
fn two_isolated_runs_share_no_workspace() {
    let f = Fixture::new();
    let one = f.prepared("amber-quiet-heron", "task-one");
    let two = f.prepared("brisk-copper-moth", "task-two");
    assert_ne!(one.path, two.path);
    for checkout in [&one, &two] {
        assert!(!Path::new(&checkout.path).starts_with(&f.project));
    }
}

/// A worktree for a project outside git is refused as unavailable rather than silently replaced by the live project.
#[test]
fn a_worktree_in_a_non_git_project_is_refused_not_degraded() {
    let f = Fixture::new();
    let plain = f.home.join("plain");
    mkdirs(&plain);
    let mut request = f.request("amber-quiet-heron", "reviewer");
    request.project_dir = plain.display().to_string();
    let refused = f
        .adapter()
        .prepare(&request)
        .expect_err("no worktree outside git");
    assert_eq!(refused.code(), "isolation-ports-worktree-unavailable");
    assert!(
        refused.to_string().contains("not a git repository"),
        "{refused}"
    );
}

// j002200 "A worktree run leaves the project tree clean": the config the run
// writes is hidden by the shared exclude, in the project and in the checkout.
/// A project laid out as `layout` names it, built by real git from the
/// fixture's own repository: a bare repository, a directory holding a bare
/// `.git` (the `<proj>` + `<proj>/.git` layout, with a linked worktree beside
/// it), the bare `.git` itself, and a work tree whose git directory is
/// elsewhere (a `.git` file).
fn project_laid_out(f: &Fixture, layout: &str) -> PathBuf {
    let base = f.home.join(format!("layout-{layout}"));
    mkdirs(&base);
    let source = f.project.display().to_string();
    match layout {
        "bare" => {
            let bare = base.join("proj.git");
            git(&base, &["clone", "-q", "--bare", &source, "proj.git"]);
            bare
        }
        "bare-dot-git" | "bare-dot-git-inside" => {
            git(&base, &["clone", "-q", "--bare", &source, "proj/.git"]);
            let dot_git = base.join("proj").join(".git");
            git(&dot_git, &["worktree", "add", "-q", "../main", "main"]);
            if layout == "bare-dot-git" {
                base.join("proj")
            } else {
                dot_git
            }
        }
        "git-dir-file" => {
            git(
                &base,
                &[
                    "clone",
                    "-q",
                    "--separate-git-dir",
                    "gitdir",
                    &source,
                    "work",
                ],
            );
            base.join("work")
        }
        other => panic!("no layout {other}"),
    }
}

/// A worktree can be prepared for every repository layout git can add one to: bare, a bare `.git` directory, and a work tree behind a `.git` file.
#[test]
fn a_worktree_is_prepared_for_every_repository_layout_git_can_add_one_to() {
    for layout in [
        "bare",
        "bare-dot-git",
        "bare-dot-git-inside",
        "git-dir-file",
    ] {
        let f = Fixture::new();
        let project = project_laid_out(&f, layout);
        let mut request = f.request("amber-quiet-heron", "reviewer");
        request.project_dir = project.display().to_string();
        let checkout = match f.adapter().prepare(&request) {
            Ok(checkout) => checkout,
            Err(refused) => panic!("{layout}: {refused}"),
        };
        assert!(
            exists(Path::new(&checkout.path).join("README.md")),
            "{layout}"
        );
        assert!(registered(&project, &checkout.path), "{layout}");
    }
}

/// The per-agent config a run writes is hidden by the shared exclude, so neither the project's nor the checkout's git status shows it.
#[test]
fn the_per_agent_config_never_appears_in_the_projects_git_status() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let wt = Path::new(&checkout.path);
    mkdirs(wt.join(".claude"));
    put(wt.join(".claude/settings.json"), "{}");
    put(wt.join("CLAUDE.md"), "context");
    put(wt.join(".mcp.json"), "{}");
    mkdirs(wt.join(".ctxloom/cache"));
    put(wt.join(".ctxloom/cache/x"), "x");
    assert_eq!(git(&f.project, &["status", "--porcelain"]).trim(), "");
    assert_eq!(git(wt, &["status", "--porcelain"]).trim(), "");
    let exclude = slurp(f.project.join(".git/info/exclude"));
    assert!(exclude.contains(EXCLUDE_HEADER), "{exclude}");
    for pattern in PATTERNS {
        assert!(exclude.contains(pattern), "{pattern} in {exclude}");
    }
}

/// Preparing twice writes the exclude block once; it is idempotent.
#[test]
fn preparing_twice_writes_the_exclude_block_once() {
    let f = Fixture::new();
    f.prepared("amber-quiet-heron", "one");
    f.prepared("amber-quiet-heron", "two");
    let exclude = slurp(f.project.join(".git/info/exclude"));
    assert_eq!(exclude.matches(EXCLUDE_HEADER).count(), 1, "{exclude}");
    assert_eq!(exclude.matches("CLAUDE.md").count(), 1, "{exclude}");
}

/// A resumed run re-enters the agent's own earlier checkout in place, keeping its work.
#[test]
fn a_resume_re_enters_the_agents_own_checkout() {
    let f = Fixture::new();
    let first = f.prepared("amber-quiet-heron", "reviewer");
    put(Path::new(&first.path).join("wip.txt"), "in flight");
    let again = f.prepared("amber-quiet-heron", "reviewer");
    assert!(again.reused);
    assert_eq!(again.path, first.path);
    assert!(exists(Path::new(&again.path).join("wip.txt")));
}

/// Anything else at the agent's checkout path is refused as unadoptable and left exactly as it was.
#[test]
fn something_else_at_the_agents_path_is_refused_and_left_alone() {
    let f = Fixture::new();
    let path = f.work_dir("amber-quiet-heron").join("reviewer");
    mkdirs(&path);
    put(path.join("mine.txt"), "mine");
    let refused = f
        .adapter()
        .prepare(&f.request("amber-quiet-heron", "reviewer"))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-unadoptable");
    assert_eq!(slurp(path.join("mine.txt")), "mine");
}

/// Scratch lists only the checkouts directly under a session's directory; stray files and the user's own worktrees are not candidates, and a session can be asked for alone.
#[test]
fn scratch_lists_only_the_checkouts_under_the_sessions_directories() {
    let f = Fixture::new();
    let a = f.prepared("amber-quiet-heron", "a");
    let b = f.prepared("brisk-copper-moth", "b");
    put(f.work_dir("amber-quiet-heron").join("a-file"), "x");
    let foreign = f.home.join("workspace/worktrees/proj--stale");
    git(
        &f.project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "stale",
            &foreign.display().to_string(),
        ],
    );
    let ws = f.adapter();
    let all = ws.scratch(None).unwrap();
    let paths: Vec<&str> = all.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert_eq!(all[0].harp, "amber-quiet-heron");
    assert!(paths.contains(&a.path.as_str()) && paths.contains(&b.path.as_str()));
    assert!(!paths.iter().any(|p| p.contains("stale")));
    let one = ws.scratch(Some("amber-quiet-heron")).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].harp, "amber-quiet-heron");
}

/// A home where nothing ever ran has no scratch checkouts, for all sessions or a named one.
#[test]
fn scratch_of_a_home_where_nothing_ever_ran_is_empty() {
    let f = Fixture::new();
    assert!(f.adapter().scratch(None).unwrap().is_empty());
    assert!(f.adapter().scratch(Some("nobody")).unwrap().is_empty());
}

/// A session is known by its directory existing, and a name that escapes is never known.
#[test]
fn a_session_is_known_by_its_directory() {
    let f = Fixture::new();
    mkdirs(f.sessions().join("amber-swift-owl"));
    let ws = f.adapter();
    assert!(ws.session_known("amber-swift-owl").unwrap());
    assert!(!ws.session_known("nobody").unwrap());
    assert!(!ws.session_known("../escape").unwrap());
}

/// A wiring with no checkouts directory lists no scratch checkouts.
#[test]
fn workspaces_with_no_checkouts_directory_list_none() {
    let f = Fixture::new();
    f.prepared("amber-swift-owl", "reviewer");
    let ws = GitWorkspaces::new(fs(), &f.home, PROJECT_ID, None, crate::fixtures::env());
    assert!(ws.scratch(None).unwrap().is_empty());
    assert!(ws.scratch(Some("amber-swift-owl")).unwrap().is_empty());
}

/// Inspecting a tree reports it clean, or unsafe when it holds uncommitted changes or only gitignored files.
#[test]
fn inspect_reads_clean_dirty_and_ignored_only_trees() {
    let f = Fixture::new();
    let clean = f.prepared("amber-quiet-heron", "clean");
    let dirty = f.prepared("amber-quiet-heron", "dirty");
    let ignored = f.prepared("amber-quiet-heron", "ignored");
    put(Path::new(&dirty.path).join("in-flight.go"), "// wip\n");
    put(Path::new(&ignored.path).join("CLAUDE.md"), "ignored\n");
    let ws = f.adapter();
    assert_eq!(
        ws.inspect(&clean.path),
        Standing::Resolved {
            repo_dir: canonical(&f.project).display().to_string(),
            safety: Safety::Clean
        }
    );
    match ws.inspect(&dirty.path) {
        Standing::Resolved {
            safety: Safety::Unsafe(why),
            ..
        } => assert!(why.contains("uncommitted changes"), "{why}"),
        other => panic!("{other:?}"),
    }
    match ws.inspect(&ignored.path) {
        Standing::Resolved {
            safety: Safety::Unsafe(why),
            ..
        } => assert!(why.contains("gitignored"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// Inspecting a directory in no repository is unresolved, never clean.
#[test]
fn inspect_of_a_directory_in_no_repository_is_unresolved() {
    let f = Fixture::new();
    let plain = f.home.join("plain");
    mkdirs(&plain);
    assert!(matches!(
        f.adapter().inspect(&plain.display().to_string()),
        Standing::Unresolved(_)
    ));
}

/// Removing a clean checkout removes the directory, drops its registration and deletes its branch when merged.
#[test]
fn removing_a_clean_checkout_removes_it_its_registration_and_its_merged_branch() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "clean");
    let removal = f.adapter().remove(&checkout.repo_dir, &checkout.path);
    assert_eq!(removal, Removal::Removed);
    assert!(!exists(&checkout.path));
    assert!(
        !registered(&f.project, &checkout.path),
        "{}",
        git(&f.project, &["worktree", "list", "--porcelain"])
    );
    let branches = git(
        &f.project,
        &["branch", "--list", "ctxloom/amber-quiet-heron/clean"],
    );
    assert_eq!(
        branches.trim(),
        "",
        "a merged branch holds nothing the repository does not"
    );
}

/// Removing a checkout drops only its own registration, so a worktree whose directory this process cannot see keeps its record.
#[test]
fn removing_a_checkout_keeps_every_other_worktrees_registration_even_out_of_sight() {
    let f = Fixture::new();
    let elsewhere = f.home.join("elsewhere");
    git(
        &f.project,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &elsewhere.display().to_string(),
        ],
    );
    let out_of_sight = f.home.join("elsewhere.unmounted");
    fs().rename(&elsewhere, &out_of_sight).unwrap();
    let checkout = f.prepared("amber-quiet-heron", "clean");
    let removal = f.adapter().remove(&checkout.repo_dir, &checkout.path);
    assert_eq!(removal, Removal::Removed);
    let records = fs()
        .read_dir(&f.project.join(".git").join("worktrees"))
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        records,
        ["elsewhere"],
        "only the removed checkout's record goes"
    );
}

/// A branch with commits nothing else has is kept when its checkout is removed.
#[test]
fn an_unmerged_branch_is_kept() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "work");
    let wt = Path::new(&checkout.path);
    put(wt.join("feature.txt"), "feature");
    git(wt, &["add", "-A"]);
    git(wt, &["commit", "-q", "-m", "feature"]);
    assert_eq!(
        f.adapter().remove(&checkout.repo_dir, &checkout.path),
        Removal::Removed
    );
    let branches = git(
        &f.project,
        &["branch", "--list", "ctxloom/amber-quiet-heron/work"],
    );
    assert!(
        branches.contains("ctxloom/amber-quiet-heron/work"),
        "{branches}"
    );
}

/// A checkout with uncommitted work is spared in place, bytes on disk and still registered with git.
#[test]
fn removing_a_checkout_with_uncommitted_work_leaves_it_in_place() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "wip");
    let wip = Path::new(&checkout.path).join("in-flight.go");
    put(&wip, "// WIP-MARKER\n");
    let removal = f.adapter().remove(&checkout.repo_dir, &checkout.path);
    assert!(matches!(removal, Removal::Left(_)), "{removal:?}");
    assert_eq!(slurp(&wip), "// WIP-MARKER\n");
    assert!(
        registered(&f.project, &checkout.path),
        "{}",
        git(&f.project, &["worktree", "list", "--porcelain"])
    );
}

/// A dirty nested worktree aborts the whole teardown, leaving its parent in place.
#[test]
fn a_dirty_nested_worktree_keeps_its_parent_in_place() {
    let f = Fixture::new();
    let parent = f.prepared("amber-quiet-heron", "parent");
    let inner = Path::new(&parent.path).join("inner");
    git(
        Path::new(&parent.path),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "inner-branch",
            &inner.display().to_string(),
        ],
    );
    put(inner.join("nested-wip.txt"), "nested");
    let removal = f.adapter().remove(&parent.repo_dir, &parent.path);
    assert!(matches!(removal, Removal::Left(_)), "{removal:?}");
    assert!(exists(inner.join("nested-wip.txt")));
}

fn exclude_of(f: &Fixture) -> String {
    slurp(f.project.join(".git/info/exclude"))
}

/// A branch an earlier run left is re-entered by a new checkout, which is reported as new while the branch is not.
#[test]
fn a_branch_an_earlier_run_left_is_re_entered() {
    let f = Fixture::new();
    git(
        &f.project,
        &["branch", "ctxloom/amber-quiet-heron/reviewer"],
    );
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    assert_eq!(checkout.branch, "ctxloom/amber-quiet-heron/reviewer");
    assert!(!checkout.reused, "the checkout is new; the branch is not");
}

/// A checkout at the agent's path registered on someone else's branch is refused as unadoptable, naming that branch.
#[test]
fn a_checkout_registered_on_another_branch_is_refused() {
    let f = Fixture::new();
    let path = f.work_dir("amber-quiet-heron").join("reviewer");
    git(
        &f.project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "someone-elses",
            &path.display().to_string(),
        ],
    );
    let refused = f
        .adapter()
        .prepare(&f.request("amber-quiet-heron", "reviewer"))
        .unwrap_err();
    assert_eq!(refused.code(), "worktree-git-unadoptable");
    assert!(refused.to_string().contains("someone-elses"), "{refused}");
}

/// The exclude block starts an empty exclude file with no leading blank line.
#[test]
fn the_exclude_block_starts_a_fresh_file_without_a_blank_line() {
    let f = Fixture::new();
    put(f.project.join(".git/info/exclude"), "");
    f.prepared("amber-quiet-heron", "one");
    assert!(
        exclude_of(&f).starts_with(EXCLUDE_HEADER),
        "{}",
        exclude_of(&f)
    );
}

/// The exclude block is put on its own line after an exclude file whose last line has no newline.
#[test]
fn the_exclude_block_follows_an_unterminated_line_on_a_line_of_its_own() {
    let f = Fixture::new();
    put(f.project.join(".git/info/exclude"), "mine");
    f.prepared("amber-quiet-heron", "one");
    assert!(
        exclude_of(&f).starts_with(&format!("mine\n{EXCLUDE_HEADER}\n")),
        "{}",
        exclude_of(&f)
    );
}

/// The exclude block follows a newline-terminated last line with no blank line between.
#[test]
fn the_exclude_block_follows_a_terminated_line_with_no_blank_between() {
    let f = Fixture::new();
    put(f.project.join(".git/info/exclude"), "mine\n");
    f.prepared("amber-quiet-heron", "one");
    assert!(
        exclude_of(&f).starts_with(&format!("mine\n{EXCLUDE_HEADER}\n")),
        "{}",
        exclude_of(&f)
    );
}

/// A config path the repository tracks and the run will overwrite is marked skip-worktree, so the overwrite does not show as a change.
#[test]
fn a_tracked_config_path_is_marked_skip_worktree() {
    let f = Fixture::new();
    put(f.project.join("CLAUDE.md"), "tracked");
    git(&f.project, &["add", "-A"]);
    git(&f.project, &["commit", "-q", "-m", "tracked config"]);
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let wt = Path::new(&checkout.path);
    let flags = git(wt, &["ls-files", "-v", "CLAUDE.md"]);
    assert!(flags.starts_with("S "), "{flags}");
    put(wt.join("CLAUDE.md"), "overwritten by the run");
    assert_eq!(git(wt, &["status", "--porcelain"]).trim(), "");
}

/// A checkouts directory that cannot be read is an error for its own session rather than an empty list.
#[test]
fn a_work_dir_that_cannot_be_read_is_an_error_for_its_own_session() {
    let f = Fixture::new();
    let work = f.work_dir("amber-quiet-heron");
    mkdirs(work.parent().unwrap());
    put(&work, "not a directory");
    let error = f.adapter().scratch(Some("amber-quiet-heron")).unwrap_err();
    assert_eq!(error.code(), "worktree-git-unreadable");
}

/// Only a single path segment names a session; empty, dot, parent and separator-bearing names are refused.
#[test]
fn only_a_single_path_segment_names_a_session() {
    for bad in ["", ".", "..", "a/b", "a\\b"] {
        assert!(!is_name(bad), "{bad:?}");
    }
    assert!(is_name("amber-quiet-heron"));
    let f = Fixture::new();
    assert!(!f.adapter().session_known("..").unwrap());
    assert!(f.adapter().scratch(Some("..")).unwrap().is_empty());
}

/// Two paths are the same when equal, even if neither exists, or when they resolve to the same place.
#[test]
fn paths_are_the_same_when_equal_or_when_they_resolve_alike() {
    let dir = root();
    let real = dir.root().join("real");
    mkdirs(&real);
    let link_path = dir.root().join("link");
    link(&real, &link_path);
    let gone = dir.root().join("gone");
    assert!(
        same_path(&*fs(), &gone, &gone),
        "equal, though neither exists"
    );
    assert!(same_path(&*fs(), &real, &link_path));
    assert!(!same_path(&*fs(), &real, &gone));
}

/// The porcelain worktree listing is read into each worktree's path and branch, with none for a detached one.
#[test]
fn the_porcelain_listing_is_read_into_each_worktree_s_path_and_branch() {
    let out = "worktree /p\nHEAD 1111\nbranch refs/heads/main\n\nworktree /h/s/wip\nHEAD 2222\nbranch refs/heads/ctxloom/s/wip\n\nworktree /h/s/loose\nHEAD 3333\ndetached\n\n";
    let listed = parse_worktree_list(out);
    let got: Vec<(PathBuf, Option<String>)> =
        listed.into_iter().map(|w| (w.path, w.branch)).collect();
    assert_eq!(
        got,
        vec![
            (PathBuf::from("/p"), Some("main".to_string())),
            (PathBuf::from("/h/s/wip"), Some("ctxloom/s/wip".to_string())),
            (PathBuf::from("/h/s/loose"), None),
        ]
    );
}

/// Git's `C:/a/b` spelling is compared with `C:\a\b` as the platform reads paths: the same directory on Windows, different ones elsewhere.
#[test]
fn git_s_spelling_of_a_windows_path_is_compared_as_the_platform_reads_it() {
    let listed = parse_worktree_list(
        "worktree C:/a/b\nbranch refs/heads/ctxloom/a/b\n\nworktree C:/a/b/inner\ndetached\n",
    );
    let target = Path::new(r"C:\a\b");
    let windows = os::host().flavor() == os::Flavor::Windows;
    assert_eq!(
        same_path(&*fs(), &listed[0].path, target),
        windows,
        "C:/a/b and C:\\a\\b"
    );
    let want: Vec<PathBuf> = if windows {
        vec![PathBuf::from("C:/a/b/inner")]
    } else {
        Vec::new()
    };
    assert_eq!(nested_under(&*fs(), &listed, target), want);
}

/// Worktrees nested under a target named through a symlink are found by their resolved paths.
#[test]
fn worktrees_nested_under_a_symlinked_target_are_found_by_their_resolved_paths() {
    let dir = root();
    let real = dir.root().join("real");
    mkdirs(&real);
    let link_path = dir.root().join("link");
    link(&real, &link_path);
    let listed = vec![
        Listed {
            path: real.clone(),
            branch: None,
        },
        Listed {
            path: real.join("inner"),
            branch: None,
        },
        Listed {
            path: dir.root().join("elsewhere"),
            branch: None,
        },
    ];
    assert_eq!(
        nested_under(&*fs(), &listed, &link_path),
        vec![real.join("inner")]
    );
}

/// A clean nested worktree is removed together with its parent.
#[test]
fn a_clean_nested_worktree_is_removed_with_its_parent() {
    let f = Fixture::new();
    let parent = f.prepared("amber-quiet-heron", "parent");
    let inner = Path::new(&parent.path).join("inner");
    git(
        Path::new(&parent.path),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "inner-branch",
            &inner.display().to_string(),
        ],
    );
    assert_eq!(
        f.adapter().remove(&parent.repo_dir, &parent.path),
        Removal::Removed
    );
    assert!(!exists(&inner));
    let listed = git(&f.project, &["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("inner"), "{listed}");
}

// S11 hardening: a hung git stops the run with a diagnostic, and never reads
// as "not a repository", "clean" or "removed".
mod hung_git {
    use std::time::Duration;

    use super::*;
    use crate::Git;

    /// A workspace whose git is a script that never finishes, with a tiny
    /// limit, over the fixture's home.
    fn hung(fixture: &Fixture) -> (file_system::Rooted, GitWorkspaces) {
        let dir = root();
        let path = dir.root().join("git");
        fixture_program::install_program(&*fs(), &path, "#!/bin/sh\nexec sleep 30\n").unwrap();
        let git = Git::new(
            fs(),
            path,
            Duration::from_millis(20),
            crate::fixtures::env(),
        );
        (dir, fixture.adapter().with_git(git))
    }

    /// Preparing with a git that hangs fails with the timeout and creates no checkout, never degrading to the live project.
    #[test]
    fn preparing_with_a_hung_git_fails_with_the_timeout_not_a_degrade() {
        if !runs_scripts() {
            return;
        }
        let fixture = Fixture::new();
        let (_stub, workspaces) = hung(&fixture);
        let request = fixture.request("amber-quiet-heron", "member-1");
        let Err(failure) = workspaces.prepare(&request) else {
            panic!("a hung git was read as an answer");
        };
        assert_eq!(failure.code(), "worktree-git-git-timed-out");
        assert!(!exists(
            fixture
                .work_dir("amber-quiet-heron")
                .join(checkout_name("member-1"))
        ));
    }

    /// Inspecting with a git that hangs is unresolved, never read as clean or not-a-repository.
    #[test]
    fn inspecting_with_a_hung_git_resolves_nothing() {
        if !runs_scripts() {
            return;
        }
        let fixture = Fixture::new();
        let (_stub, workspaces) = hung(&fixture);
        let standing = workspaces.inspect(&fixture.project.display().to_string());
        let Standing::Unresolved(why) = standing else {
            panic!("a hung git resolved a repository: {standing:?}");
        };
        assert!(why.contains("did not finish within 20ms"), "{why}");
    }

    /// Removing with a git that hangs leaves the checkout in place and says why.
    #[test]
    fn removing_with_a_hung_git_leaves_the_checkout_in_place() {
        if !runs_scripts() {
            return;
        }
        let fixture = Fixture::new();
        let checkout = fixture.prepared("amber-quiet-heron", "member-1");
        let (_stub, workspaces) = hung(&fixture);
        let Removal::Left(why) = workspaces.remove(&checkout.repo_dir, &checkout.path) else {
            panic!("a hung git removed a checkout");
        };
        assert!(why.contains("did not finish within 20ms"), "{why}");
        assert!(is_dir(&checkout.path));
    }
}

/// Files placed in a checkout are hidden from git and taken out before its removal, since an excluded file would otherwise read as work and keep the checkout.
#[test]
fn files_placed_in_a_checkout_are_hidden_and_taken_out_before_its_removal() {
    let f = Fixture::new();
    let mut request = f.request("amber-quiet-heron", "reviewer");
    request.artifact_patterns = vec![".claude/commands/".to_string()];
    let Ok(checkout) = f.adapter().prepare(&request) else {
        panic!("no checkout");
    };
    let ws = f.adapter();
    let rel = ".claude/commands/demo-example.md".to_string();
    ws.place_files(&checkout.path, &[PlacedFile::plain(&rel, b"BODY")])
        .unwrap();
    let placed = Path::new(&checkout.path).join(&rel);
    assert_eq!(slurp(&placed), "BODY");
    assert_eq!(
        git(Path::new(&checkout.path), &["status", "--porcelain"]).trim(),
        ""
    );
    assert!(matches!(
        ws.remove(&checkout.repo_dir, &checkout.path),
        Removal::Left(_)
    ));
    ws.remove_files(&checkout.path, &[rel]);
    assert!(!exists(&placed));
    assert_eq!(
        ws.remove(&checkout.repo_dir, &checkout.path),
        Removal::Removed
    );
}

/// A placed file declared executable is written executable and every other one is not.
#[test]
fn a_placed_file_that_is_executable_is_written_executable() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let script = ".claude/skills/reviewer/scripts/run.sh";
    let body = ".claude/skills/reviewer/SKILL.md";
    f.adapter()
        .place_files(
            &checkout.path,
            &[
                PlacedFile {
                    executable: true,
                    ..PlacedFile::plain(script, b"#!/bin/sh\n")
                },
                PlacedFile::plain(body, b"BODY"),
            ],
        )
        .unwrap();
    let mode = |rel: &str| {
        fs().metadata(&Path::new(&checkout.path).join(rel))
            .unwrap()
            .mode
            .map(|m| m.bits() & 0o111)
    };
    // Windows keeps no mode.
    let kept = |bits: u32| (os::host().flavor() == os::Flavor::Unix).then_some(bits);
    assert_eq!(mode(script), kept(0o111));
    assert_eq!(mode(body), kept(0));
}

/// Taking a placed file out removes only the directories it leaves empty; one still holding another file stays.
#[test]
fn taking_a_placed_file_out_keeps_a_directory_that_still_holds_one() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let ws = f.adapter();
    let gone = ".claude/commands/gone.md".to_string();
    let kept = ".claude/commands/kept.md".to_string();
    ws.place_files(
        &checkout.path,
        &[
            PlacedFile::plain(&gone, b"GONE"),
            PlacedFile::plain(&kept, b"KEPT"),
        ],
    )
    .unwrap();
    ws.remove_files(&checkout.path, std::slice::from_ref(&gone));
    let root = Path::new(&checkout.path);
    assert!(!exists(root.join(&gone)));
    assert_eq!(slurp(root.join(&kept)), "KEPT");
}

/// A placed file whose path climbs out of the checkout is refused and nothing is written.
#[test]
fn a_placed_file_may_not_climb_out_of_its_checkout() {
    let f = Fixture::new();
    let checkout = f.prepared("amber-quiet-heron", "reviewer");
    let refused = f
        .adapter()
        .place_files(&checkout.path, &[PlacedFile::plain("../escape.md", b"x")]);
    assert!(refused.is_err());
    assert!(!exists(Path::new(&checkout.path).join("../escape.md")));
}
