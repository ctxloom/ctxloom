//! The `Remotes` port over real git, against repositories made in temporary
//! directories (ADR 0015's local-git-remote approach).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use deps_ports::{CachePath, Remotes, Repository};
use file_system::Os;

use coded_diagnostic::Diagnostic;

use super::*;
use crate::fixtures::{
    canonical, exists, is_dir, link, mkdirs, names, put, put_exec, remove, rename, root,
    runs_scripts, slurp,
};

/// git in `dir`, with an identity of its own; its stdout.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", crate::fixtures::path())
        .env("HOME", dir)
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.test")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.test")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// The identity a publish commits as: the user's own configuration, here the
/// environment.
fn identity() -> Vec<(&'static str, OsString)> {
    [
        ("GIT_AUTHOR_NAME", "Alice"),
        ("GIT_AUTHOR_EMAIL", "alice@example.test"),
        ("GIT_COMMITTER_NAME", "Alice"),
        ("GIT_COMMITTER_EMAIL", "alice@example.test"),
    ]
    .map(|(key, value)| (key, OsString::from(value)))
    .to_vec()
}

/// The repository at `url`, cached where the application would say: its host
/// (none for a file address) and path, `.git` dropped. Any other place would
/// do to the adapter; this one is only a plausible one.
/// Nothing committed executable.
fn none() -> std::collections::BTreeSet<String> {
    Default::default()
}

fn repo(url: &str) -> Repository {
    let path = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = path.strip_suffix(".git").unwrap_or(path);
    // A `:` (a port's, a Windows drive's) is no part of a name every host can
    // make a directory of.
    let segments = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| s.replace(':', "_"))
        .collect();
    Repository {
        url: url.to_string(),
        cache: CachePath::new(segments).expect("plain names"),
    }
}

/// The `file://` URL git reads for the absolute `path`: `file:///a/b`, and
/// on Windows `file:///C:/a/b`.
fn file_url_of(path: &Path) -> String {
    let shown = path.display().to_string();
    match os::host().flavor() {
        os::Flavor::Unix => format!("file://{shown}"),
        os::Flavor::Windows => format!("file:///{}", shown.replace('\\', "/")),
    }
}

/// A bare repository and the working clone that pushes to it.
struct Origin {
    root: file_system::Rooted,
    bare: PathBuf,
    work: PathBuf,
}

impl Origin {
    fn new() -> Origin {
        let root = root();
        let (bare, work) = (root.root().join("remote.git"), root.root().join("work"));
        git(root.root(), &["init", "--bare", "-b", "main", "remote.git"]);
        git(root.root(), &["init", "-b", "main", "work"]);
        git(
            &work,
            &["remote", "add", "origin", bare.to_str().expect("utf-8")],
        );
        git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        Origin { root, bare, work }
    }

    fn url(&self) -> String {
        file_url_of(&self.bare)
    }

    /// A commit writing these files (an execute bit where `true`); its sha.
    fn commit(&self, files: &[(&str, &str, bool)]) -> String {
        for (path, text, executable) in files {
            let at = self.work.join(path);
            mkdirs(at.parent().expect("a parent"));
            if *executable {
                put_exec(&at, text);
            } else {
                put(&at, text);
            }
        }
        git(&self.work, &["add", "-A"]);
        // The bit is committed as asked, on a host that keeps none on disk
        // too (Windows, where git takes no mode from the file).
        for (path, _, executable) in files {
            let chmod = if *executable {
                "--chmod=+x"
            } else {
                "--chmod=-x"
            };
            git(&self.work, &["update-index", chmod, path]);
        }
        git(&self.work, &["commit", "-q", "-m", "commit"]);
        git(&self.work, &["push", "-q", "origin", "main"]);
        git(&self.work, &["rev-parse", "HEAD"])
    }

    fn remove(&self, paths: &[&str]) -> String {
        for path in paths {
            remove(self.work.join(path));
        }
        git(&self.work, &["add", "-A"]);
        git(&self.work, &["commit", "-q", "-m", "remove"]);
        git(&self.work, &["push", "-q", "origin", "main"]);
        git(&self.work, &["rev-parse", "HEAD"])
    }

    fn tag(&self, name: &str) {
        git(&self.work, &["tag", name]);
        git(
            &self.work,
            &["push", "-q", "origin", &format!("refs/tags/{name}")],
        );
    }

    /// The remote taken off the air: its repository renamed away.
    fn vanish(&self) {
        rename(&self.bare, self.root.root().join("remote.git.gone"));
    }
}

struct Cache {
    remotes: GitRemotes,
    dir: file_system::Rooted,
}

fn cache() -> Cache {
    cache_with(crate::fixtures::env())
}

/// A cache whose git runs in `env`.
fn cache_with(env: Arc<EnvSnapshot>) -> Cache {
    let dir = root();
    let cwd = env.cwd().expect("a working directory");
    let fs = Arc::new(Os::new(os::host(), &cwd).expect("the filesystem"));
    Cache {
        remotes: GitRemotes::new(fs, dir.root().to_path_buf(), env),
        dir,
    }
}

const BUNDLE: &str = ".ctxloom/content/bundles/v2";

fn demo(origin: &Origin) -> String {
    origin.commit(&[
        (&format!("{BUNDLE}/demo/bundle.yaml"), "version: 1\n", false),
        (&format!("{BUNDLE}/demo/fragments/a.md"), "A\n", false),
        (
            &format!("{BUNDLE}/demo/scripts/run.sh"),
            "#!/bin/sh\n",
            true,
        ),
    ])
}

/// `ensure` clones a repository once below the cache root, by host and path, and never re-fetches a clone it already has.
#[test]
fn test_ensure_clones_once_and_does_not_fetch_a_clone_it_has() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache();
    c.remotes.ensure(&repo(&origin.url())).expect("clones");
    let dir = c.remotes.clone_dir(&repo(&origin.url()));
    assert!(
        dir.starts_with(c.dir.root()) && is_dir(dir.join(".git")),
        "{}",
        dir.display()
    );
    assert!(
        !exists(dir.join(BUNDLE)),
        "no checkout: nothing is read from a working tree"
    );
    let second = origin.commit(&[(&format!("{BUNDLE}/demo/fragments/b.md"), "B\n", false)]);
    c.remotes.ensure(&repo(&origin.url())).expect("is there");
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&origin.url()), "main")
            .expect("resolves"),
        first
    );
    c.remotes.refresh(&repo(&origin.url())).expect("fetches");
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&origin.url()), "main")
            .expect("resolves"),
        second
    );
}

/// `refresh` clones what is missing, and a clone that fails leaves no partial directory behind.
#[test]
fn test_refresh_clones_what_is_not_there_and_a_failed_clone_leaves_nothing_behind() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache();
    c.remotes.refresh(&repo(&origin.url())).expect("clones");
    let missing = file_url_of(&origin.root.root().join("nowhere.git"));
    let refused = c
        .remotes
        .ensure(&repo(&missing))
        .expect_err("no such repository");
    assert!(
        refused
            .to_string()
            .starts_with("remote-git-said label=clone "),
        "{refused}"
    );
    assert!(!exists(c.remotes.clone_dir(&repo(&missing))));
    assert!(c.remotes.refresh(&repo(&missing)).is_err());
}

/// A branch resolves to its remote-tracking tip, so a stale local checkout never leaks into what is served.
#[test]
fn test_a_branch_is_its_remote_tracking_tip_whatever_the_clone_has_checked_out() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache();
    c.remotes.ensure(&repo(&origin.url())).expect("clones");
    let second = origin.commit(&[(&format!("{BUNDLE}/demo/fragments/a.md"), "A2\n", false)]);
    c.remotes.refresh(&repo(&origin.url())).expect("fetches");
    let dir = c.remotes.clone_dir(&repo(&origin.url()));
    git(&dir, &["reset", "--hard", &first]);
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&origin.url()), "main")
            .expect("resolves"),
        second
    );
    let tree = c
        .remotes
        .read_bundle(&repo(&origin.url()), &second, "demo")
        .expect("reads")
        .expect("a bundle");
    assert_eq!(tree["fragments/a.md"], b"A2\n");
}

/// A version resolves as a branch first, then a tag, then a commit.
#[test]
fn test_versions_resolve_as_branch_then_tag_then_commit() {
    let origin = Origin::new();
    let first = demo(&origin);
    origin.tag("v1.0.0");
    let second = origin.commit(&[(&format!("{BUNDLE}/demo/fragments/b.md"), "B\n", false)]);
    git(&origin.work, &["branch", "release", &first]);
    git(
        &origin.work,
        &["push", "-q", "origin", "refs/heads/release"],
    );
    origin.tag("release");
    let c = cache();
    let url = origin.url();
    c.remotes.refresh(&repo(&url)).expect("clones");
    assert_eq!(
        c.remotes.tags(&repo(&url)).expect("tags"),
        vec!["release", "v1.0.0"]
    );
    assert_eq!(
        c.remotes.resolve_ref(&repo(&url), "main").expect("branch"),
        second
    );
    assert_eq!(
        c.remotes.resolve_ref(&repo(&url), "v1.0.0").expect("tag"),
        first
    );
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&url), &second[..9])
            .expect("abbreviated"),
        second
    );
    assert_eq!(
        c.remotes.resolve_ref(&repo(&url), &second).expect("full"),
        second
    );
    assert_eq!(
        c.remotes.resolve_tag(&repo(&url), "v1.0.0").expect("tag"),
        first
    );
    // A branch and a tag of one name: the generic lookup says the branch, the
    // tag lookup the tag.
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&url), "release")
            .expect("branch"),
        first
    );
    assert_eq!(
        c.remotes.resolve_tag(&repo(&url), "release").expect("tag"),
        second
    );
    for refused in ["nope", "not-hex-zz", "ab"] {
        assert_eq!(
            c.remotes
                .resolve_ref(&repo(&url), refused)
                .expect_err(refused)
                .to_string(),
            format!("remote-git-unknown-revision name={refused}")
        );
    }
    assert_eq!(
        c.remotes
            .resolve_tag(&repo(&url), "main")
            .expect_err("a branch")
            .to_string(),
        "remote-git-unknown-tag name=main"
    );
}

/// The default branch is what the remote HEAD points at, falling back to `main` then `master`.
#[test]
fn test_the_default_branch_is_what_the_remote_head_points_at_else_main_or_master() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache();
    c.remotes.ensure(&repo(&origin.url())).expect("clones");
    assert_eq!(
        c.remotes
            .default_branch(&repo(&origin.url()))
            .expect("a branch"),
        "main"
    );
    let dir = c.remotes.clone_dir(&repo(&origin.url()));
    // With the remote's HEAD ref gone, the clone's own branches say.
    git(
        &dir,
        &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
    );
    assert_eq!(
        c.remotes
            .default_branch(&repo(&origin.url()))
            .expect("main"),
        "main"
    );
    git(&dir, &["branch", "-m", "main", "master"]);
    git(
        &dir,
        &[
            "update-ref",
            "refs/remotes/origin/master",
            "refs/remotes/origin/main",
        ],
    );
    git(&dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(
        c.remotes
            .default_branch(&repo(&origin.url()))
            .expect("master"),
        "master"
    );
    git(&dir, &["update-ref", "-d", "refs/remotes/origin/master"]);
    assert_eq!(
        c.remotes
            .default_branch(&repo(&origin.url()))
            .expect_err("none")
            .to_string(),
        "remote-git-no-default-branch"
    );
}

/// A bundle is read at a commit with its files' bytes; no committed mode is read, since a skill's sidecar says what is executable.
#[test]
fn test_a_bundle_is_read_at_a_commit_with_its_bytes() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache();
    let url = origin.url();
    c.remotes.ensure(&repo(&url)).expect("clones");
    let tree = c
        .remotes
        .read_bundle(&repo(&url), &first, "demo")
        .expect("reads")
        .expect("a bundle");
    let paths: Vec<&str> = tree.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        vec!["bundle.yaml", "fragments/a.md", "scripts/run.sh"]
    );
    assert_eq!(tree["fragments/a.md"], b"A\n");
    assert_eq!(
        c.remotes
            .read_bundle(&repo(&url), &first, "absent")
            .expect("reads"),
        None
    );
    assert!(c
        .remotes
        .read_bundle(&repo(&url), &"0".repeat(40), "demo")
        .is_err());
    // The tree of an earlier commit is the tree of that commit.
    let second = origin.commit(&[(&format!("{BUNDLE}/demo/fragments/a.md"), "A2\n", false)]);
    c.remotes.refresh(&repo(&url)).expect("fetches");
    let earlier = c
        .remotes
        .read_bundle(&repo(&url), &first, "demo")
        .expect("reads")
        .expect("a bundle");
    assert_eq!(earlier["fragments/a.md"], b"A\n");
    let later = c
        .remotes
        .read_bundle(&repo(&url), &second, "demo")
        .expect("reads")
        .expect("a bundle");
    assert_eq!(later["fragments/a.md"], b"A2\n");
}

/// A bundle's tree id is git's own for that path at the commit, differs between commits, and is absent when the commit lacks the bundle.
#[test]
fn test_a_bundles_tree_id_is_gits_own_at_the_commit() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache();
    let url = origin.url();
    c.remotes.ensure(&repo(&url)).expect("clones");
    let tree = c
        .remotes
        .bundle_tree(&repo(&url), &first, "demo")
        .expect("a tree");
    let listed = git(
        &origin.bare,
        &["ls-tree", &first, &format!("{BUNDLE}/demo")],
    );
    assert!(
        listed.contains(&format!("tree {tree}\t")),
        "{tree} is not git's: {listed}"
    );
    assert!(c
        .remotes
        .bundle_tree(&repo(&url), &first, "absent")
        .is_err());
    let second = origin.commit(&[(&format!("{BUNDLE}/demo/fragments/a.md"), "A2\n", false)]);
    c.remotes.refresh(&repo(&url)).expect("fetches");
    let later = c
        .remotes
        .bundle_tree(&repo(&url), &second, "demo")
        .expect("a tree");
    assert_ne!(later, tree);
}

/// Binary bytes are read back exactly, and a symlink is not counted as a file of the bundle.
#[test]
fn test_binary_bytes_survive_and_a_link_is_not_a_file_of_the_tree() {
    let origin = Origin::new();
    let dir = origin.work.join(BUNDLE).join("demo");
    mkdirs(&dir);
    put(dir.join("bundle.yaml"), "version: 1\n");
    put(dir.join("blob.bin"), [0u8, 1, 2, 255, b'\n', 0, b'\n']);
    link(os::fixture("/etc/passwd"), dir.join("link"));
    git(&origin.work, &["add", "-A"]);
    git(&origin.work, &["commit", "-q", "-m", "binary"]);
    git(&origin.work, &["push", "-q", "origin", "main"]);
    let sha = git(&origin.work, &["rev-parse", "HEAD"]);
    let c = cache();
    c.remotes.ensure(&repo(&origin.url())).expect("clones");
    let tree = c
        .remotes
        .read_bundle(&repo(&origin.url()), &sha, "demo")
        .expect("reads")
        .expect("a bundle");
    assert_eq!(tree["blob.bin"], vec![0u8, 1, 2, 255, b'\n', 0, b'\n']);
    assert!(!tree.contains_key("link"));
}

/// The bundles at the tip are listed, and each can be asked after by name.
#[test]
fn test_bundles_are_listed_and_asked_after_at_the_tip() {
    let origin = Origin::new();
    origin.commit(&[
        (&format!("{BUNDLE}/zeta/bundle.yaml"), "v: 1\n", false),
        (&format!("{BUNDLE}/team/rules/bundle.yaml"), "v: 1\n", false),
        (
            &format!("{BUNDLE}/team/rules/skills/x/bundle.yaml"),
            "v: 1\n",
            false,
        ),
        (&format!("{BUNDLE}/team/notes.md"), "not a bundle\n", false),
        (&format!("{BUNDLE}/alpha/bundle.yaml"), "v: 1\n", false),
        ("README.md", "hi\n", false),
    ]);
    let c = cache();
    let url = origin.url();
    c.remotes.ensure(&repo(&url)).expect("clones");
    assert_eq!(
        c.remotes.list_bundles(&repo(&url)).expect("lists"),
        vec!["alpha", "team/rules", "zeta"]
    );
    assert!(c.remotes.has_bundle(&repo(&url), "alpha").expect("asks"));
    assert!(c
        .remotes
        .has_bundle(&repo(&url), "team/rules")
        .expect("asks"));
    assert!(
        !c.remotes.has_bundle(&repo(&url), "team").expect("asks"),
        "a directory without a manifest is no bundle"
    );
    assert!(!c.remotes.has_bundle(&repo(&url), "absent").expect("asks"));
}

/// A cache whose git is a script that logs each invocation's subcommand, then
/// runs the real git: (the cache, its directory, the log's path).
fn counting_cache() -> (Cache, file_system::Rooted, std::path::PathBuf) {
    let tools = root();
    let log = tools.root().join("git.log");
    let program = tools.root().join("git");
    let body = format!(
        "#!/bin/sh\necho \"$1\" >> {}\nexec git \"$@\"\n",
        log.display()
    );
    fixture_program::install_program(&*crate::fixtures::fs(), &program, &body).unwrap();
    let env = crate::fixtures::env();
    let git = crate::Git::new(&program, crate::DEFAULT_TIMEOUT, Arc::clone(&env));
    let c = cache_with(env);
    let c = Cache {
        remotes: c.remotes.with_git(git),
        dir: c.dir,
    };
    (c, tools, log)
}

fn git_calls(log: &std::path::Path) -> usize {
    if exists(log) {
        slurp(log).lines().count()
    } else {
        0
    }
}

/// Asking after N bundles runs git a number of times that does not grow with N.
#[test]
fn test_asking_after_many_bundles_runs_git_a_constant_number_of_times() {
    if !runs_scripts() {
        return;
    }
    let origin = Origin::new();
    let names: Vec<String> = (0..8).map(|i| format!("bundle-{i}")).collect();
    let files: Vec<(String, &str, bool)> = names
        .iter()
        .map(|n| (format!("{BUNDLE}/{n}/bundle.yaml"), "v: 1\n", false))
        .collect();
    let borrowed: Vec<(&str, &str, bool)> =
        files.iter().map(|(p, t, x)| (p.as_str(), *t, *x)).collect();
    origin.commit(&borrowed);
    let (c, _tools, log) = counting_cache();
    let url = origin.url();
    c.remotes.refresh(&repo(&url)).expect("clones");
    let before = git_calls(&log);
    for name in &names {
        assert!(c.remotes.has_bundle(&repo(&url), name).expect("asks"));
    }
    assert!(!c.remotes.has_bundle(&repo(&url), "absent").expect("asks"));
    let used = git_calls(&log) - before;
    assert!(
        used <= 4,
        "{used} git runs for {} questions",
        names.len() + 1
    );
}

/// A bundle deleted upstream stays readable until the next fetch and is gone after it.
#[test]
fn test_what_upstream_removed_is_gone_after_a_fetch_and_not_before() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache();
    let url = origin.url();
    c.remotes.ensure(&repo(&url)).expect("clones");
    origin.remove(&[
        &format!("{BUNDLE}/demo/bundle.yaml"),
        &format!("{BUNDLE}/demo/fragments/a.md"),
        &format!("{BUNDLE}/demo/scripts/run.sh"),
    ]);
    assert!(
        c.remotes.has_bundle(&repo(&url), "demo").expect("asks"),
        "the clone has not seen it"
    );
    c.remotes.refresh(&repo(&url)).expect("fetches");
    assert!(!c.remotes.has_bundle(&repo(&url), "demo").expect("asks"));
}

/// An unreachable remote fails the fetch but leaves the existing clone readable.
#[test]
fn test_a_remote_that_cannot_be_read_fails_the_fetch_and_the_clone_stays_readable() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache();
    let url = origin.url();
    c.remotes.ensure(&repo(&url)).expect("clones");
    origin.vanish();
    let refused = c.remotes.refresh(&repo(&url)).expect_err("unreachable");
    assert!(
        refused
            .to_string()
            .starts_with("remote-git-said label=fetch "),
        "{refused}"
    );
    assert!(c
        .remotes
        .read_bundle(&repo(&url), &first, "demo")
        .expect("still reads")
        .is_some());
}

/// A repository that was never cloned cannot be read.
#[test]
fn test_what_was_never_cloned_cannot_be_read() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache();
    let url = origin.url();
    let said = c.remotes.tags(&repo(&url)).expect_err("not cloned");
    assert!(
        said.to_string().starts_with("remote-git-not-cloned url="),
        "{said}"
    );
    assert!(c.remotes.resolve_ref(&repo(&url), "main").is_err());
    assert!(c.remotes.read_bundle(&repo(&url), "abc", "demo").is_err());
    assert!(c.remotes.list_bundles(&repo(&url)).is_err());
    assert!(c.remotes.has_bundle(&repo(&url), "demo").is_err());
    assert!(c.remotes.default_branch(&repo(&url)).is_err());
    assert!(c.remotes.resolve_tag(&repo(&url), "x").is_err());
}

/// The adapter clones below the cache under exactly the path segments the application hands it.
#[test]
fn test_a_clone_is_kept_exactly_under_the_segments_it_is_handed() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache();
    let handed = Repository {
        url: origin.url(),
        cache: CachePath::new(vec!["any".to_string(), "place".to_string()]).expect("plain"),
    };
    c.remotes.ensure(&handed).expect("clones");
    assert_eq!(
        c.remotes.clone_dir(&handed),
        c.dir.root().join("any").join("place")
    );
    assert!(is_dir(c.dir.root().join("any/place/.git")));
    assert!(c.remotes.tags(&handed).is_ok());
    // The same address under other segments is not cloned yet.
    let elsewhere = Repository {
        cache: CachePath::new(vec!["else".to_string()]).expect("plain"),
        ..handed
    };
    let why = c.remotes.tags(&elsewhere).expect_err("not cloned there");
    assert!(
        why.to_string().starts_with("remote-git-not-cloned url="),
        "{why}"
    );
}

/// A file URL spells the path with forward slashes from the top, on both Unix and Windows.
#[test]
fn test_a_file_url_spells_the_path_with_slashes_from_the_top() {
    assert_eq!(
        file_url(os::Flavor::Unix, Path::new("/srv/r.git")),
        "file:///srv/r.git"
    );
    assert_eq!(
        file_url(os::Flavor::Windows, Path::new(r"C:\Users\u\r.git")),
        "file:///C:/Users/u/r.git"
    );
}

/// A Windows verbatim path loses its `\\?\` prefix in a file URL, a verbatim UNC share becomes the host form, and Unix leaves such a name alone.
#[test]
fn test_a_windows_verbatim_path_is_a_file_url_without_its_prefix() {
    assert_eq!(
        file_url(os::Flavor::Windows, Path::new(r"\\?\C:\Users\u\r.git")),
        "file:///C:/Users/u/r.git"
    );
    assert_eq!(
        file_url(os::Flavor::Windows, Path::new(r"\\?\UNC\srv\share\r.git")),
        "file://srv/share/r.git"
    );
    // Only the Windows flavor knows the prefix: on unix it is a file name.
    assert_eq!(
        file_url(os::Flavor::Unix, Path::new("/a/?/b")),
        "file:///a/?/b"
    );
}

/// A local path is turned into the file URL of the repository there, and a directory with no repository is refused.
#[test]
fn test_a_path_is_the_file_url_of_the_repository_there() {
    let origin = Origin::new();
    let c = cache();
    let url = c
        .remotes
        .local_repository(origin.bare.to_str().expect("utf-8"))
        .expect("a repository");
    assert_eq!(url, file_url_of(&canonical(&origin.bare)));
    assert!(c
        .remotes
        .local_repository(origin.work.to_str().expect("utf-8"))
        .is_ok());
    let refused = c
        .remotes
        .local_repository(origin.root.root().to_str().expect("utf-8"))
        .expect_err("no repository");
    assert_eq!(refused.code(), "remote-git-no-repository", "{refused}");
}

/// Publishing lands the files as one new commit on top of the existing history of the plain git remote.
#[test]
fn test_a_publish_lands_files_as_one_commit_beside_the_history() {
    let origin = Origin::new();
    let before = demo(&origin);
    let c = cache_with(crate::fixtures::env_with(&identity()));
    let files: BTreeMap<String, Vec<u8>> = BTreeMap::from([
        (
            format!("{BUNDLE}/authored/bundle.yaml"),
            b"description: authored\n".to_vec(),
        ),
        (
            format!("{BUNDLE}/authored/fragments/example.md"),
            b"# Example\n".to_vec(),
        ),
    ]);
    let commit = c
        .remotes
        .publish(
            &repo(&origin.url()),
            &files,
            &none(),
            "Update bundle: authored",
        )
        .expect("publishes");
    assert_eq!(git(&origin.bare, &["rev-parse", "main"]), commit);
    assert_eq!(
        git(
            &origin.bare,
            &["rev-list", "--count", &format!("{before}..main")]
        ),
        "1"
    );
    assert_eq!(
        git(&origin.bare, &["log", "-1", "--format=%s", "main"]),
        "Update bundle: authored"
    );
    assert_eq!(
        git(&origin.bare, &["log", "-1", "--format=%an", "main"]),
        "Alice"
    );
    assert_eq!(
        git(
            &origin.bare,
            &[
                "show",
                &format!("main:{BUNDLE}/authored/fragments/example.md")
            ]
        ),
        "# Example"
    );
    assert_eq!(
        git(
            &origin.bare,
            &["show", &format!("main:{BUNDLE}/demo/fragments/a.md")]
        ),
        "A"
    );
    // Nothing to change is nothing to publish: the tip stands.
    let again = c
        .remotes
        .publish(&repo(&origin.url()), &files, &none(), "again")
        .expect("publishes");
    assert_eq!(again, commit);
    assert_eq!(git(&origin.bare, &["rev-list", "--count", "main"]), "2");
    // No working clone is left in the cache.
    let leftovers = names(c.dir.root());
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// A publish commits the files declared executable as 100755 and every other file as 100644, on every OS.
#[test]
fn test_a_publish_commits_executable_the_files_it_is_told_and_no_others() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache_with(crate::fixtures::env_with(&identity()));
    let script = format!("{BUNDLE}/authored/skills/s/run.sh");
    let plain = format!("{BUNDLE}/authored/skills/s/SKILL.md");
    let files: BTreeMap<String, Vec<u8>> = BTreeMap::from([
        (script.clone(), b"#!/bin/sh\n".to_vec()),
        (plain.clone(), b"---\nname: s\n---\n".to_vec()),
    ]);
    let told = std::collections::BTreeSet::from([script.clone()]);
    c.remotes
        .publish(
            &repo(&origin.url()),
            &files,
            &told,
            "Update bundle: authored",
        )
        .expect("publishes");
    let mode = |path: &str| {
        git(&origin.bare, &["ls-tree", "main", "--", path])
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(mode(&script), "100755");
    assert_eq!(mode(&plain), "100644");
}

/// A publish to an unreachable repository fails and leaves no working clone.
#[test]
fn test_a_publish_to_a_repository_that_cannot_be_reached_fails_and_leaves_no_clone() {
    let origin = Origin::new();
    demo(&origin);
    let c = cache_with(crate::fixtures::env_with(&identity()));
    let url = origin.url();
    origin.vanish();
    let files = BTreeMap::from([("a.txt".to_string(), b"a".to_vec())]);
    assert!(c
        .remotes
        .publish(&repo(&url), &files, &none(), "m")
        .is_err());
    let leftovers = names(c.dir.root()).len();
    assert_eq!(leftovers, 0);
}

/// An inherited `GIT_DIR` cannot redirect the clone, because repository-location variables are stripped.
#[test]
fn test_an_inherited_git_dir_does_not_steer_the_repository() {
    let origin = Origin::new();
    let first = demo(&origin);
    let c = cache_with(crate::fixtures::env_with(&[
        (
            "GIT_DIR",
            origin.root.root().join("elsewhere").into_os_string(),
        ),
        (
            "GIT_WORK_TREE",
            origin.root.root().as_os_str().to_os_string(),
        ),
    ]));
    c.remotes
        .ensure(&repo(&origin.url()))
        .expect("clones all the same");
    assert_eq!(
        c.remotes
            .resolve_ref(&repo(&origin.url()), "main")
            .expect("resolves"),
        first
    );
}

/// A clone only ever clears and fills a place below the cache, never the cache itself, an empty path or anything beyond.
#[test]
fn test_a_clone_is_made_only_in_a_place_of_the_cache() {
    let fs = Arc::new(file_system::Rooted::temp().expect("a rooted filesystem"));
    let mode = os::Mode::DIR;
    for dir in ["/c/inner", "/c/beside"] {
        fs.create_dir_all(Path::new(dir), mode)
            .expect("a directory");
        fs.write_atomic(
            &Path::new(dir).join("keep.txt"),
            b"mine",
            file_system::Perms::Exact(os::Mode::from_bits(0o644)),
        )
        .expect("a file");
    }
    let remotes = GitRemotes::new(
        fs.clone(),
        PathBuf::from("/c/inner"),
        crate::fixtures::env(),
    );
    for place in [
        "",
        ".",
        "/c/inner",
        "/c/beside",
        "/c/inner/..",
        "/c/inner/x/../../beside",
        "/c",
    ] {
        let refused = remotes
            .clone_into("file:///nowhere.git", Path::new(place), false)
            .expect_err("refused");
        assert_eq!(
            refused.code(),
            "remote-git-outside-cache",
            "{place:?}: {refused}"
        );
    }
    for kept in ["/c/inner/keep.txt", "/c/beside/keep.txt"] {
        assert!(fs.exists(Path::new(kept)).unwrap_or(false), "{kept}");
    }
}

// A token for a private repository reaches git only through its environment:
// never argv, never the URL, never an error's text, never the clone's config.
mod credentials {
    use super::*;

    const TOKEN: &str = "ghp_sekrit0123456789"; // gitleaks:allow

    fn with_token(c: Cache) -> Cache {
        Cache {
            remotes: c.remotes.with_credentials(
                Arc::new(|name| (name == "GH_TOKEN").then(|| TOKEN.to_string())),
                Arc::new(|_| vec!["GH_TOKEN".to_string()]),
            ),
            dir: c.dir,
        }
    }

    /// A private repository's token reaches git as extra-header configuration in the environment, not through arguments.
    #[test]
    fn test_the_header_reaches_git_as_configuration_from_the_environment() {
        let c = with_token(cache());
        let credential = c.remotes.credential("https://example.test/o/r");
        let out = command::Git::new("git", command::DEFAULT_TIMEOUT, crate::fixtures::env())
            .run_with(
                None,
                &["config", "--get", "http.https://example.test/.extraheader"],
                None,
                &credential,
            )
            .expect("git sees the header");
        let seen = String::from_utf8_lossy(&out);
        assert!(seen.starts_with("AUTHORIZATION: basic "), "{seen}");
    }

    /// A failed authenticated clone's error contains neither the token nor its authorization header.
    #[test]
    fn test_a_failed_clone_names_neither_the_token_nor_its_header() {
        let c = with_token(cache());
        let err = c
            .remotes
            .ensure(&repo("https://127.0.0.1:1/o/r"))
            .expect_err("nothing listens there");
        let err = err.to_string();
        assert!(
            !err.contains(TOKEN)
                && !err.contains("basic ")
                && !err.to_lowercase().contains("authorization"),
            "{err}"
        );
        assert!(err.starts_with("remote-git-said label=clone "), "{err}");
    }

    /// A public clone with no token behaves as before and sends no credential.
    #[test]
    fn test_an_unauthenticated_public_clone_is_unchanged() {
        let origin = Origin::new();
        demo(&origin);
        let plain = cache();
        plain.remotes.ensure(&repo(&origin.url())).expect("clones");
        let keyed = with_token(cache());
        keyed.remotes.ensure(&repo(&origin.url())).expect("clones");
        keyed
            .remotes
            .refresh(&repo(&origin.url()))
            .expect("fetches");
        let dir = keyed.remotes.clone_dir(&repo(&origin.url()));
        let config = slurp(dir.join(".git/config"));
        assert!(
            !config.contains(TOKEN) && !config.to_lowercase().contains("extraheader"),
            "{config}"
        );
        assert_eq!(
            keyed
                .remotes
                .resolve_ref(&repo(&origin.url()), "main")
                .expect("resolves"),
            plain
                .remotes
                .resolve_ref(&repo(&origin.url()), "main")
                .expect("resolves"),
        );
        assert!(keyed.remotes.credential(&origin.url()).pairs().is_empty());
    }
}

// S11 hardening: a hung git fails the call at its limit, with the limit named,
// and is never read as an answer about the repository.
mod hung_git {
    use super::*;
    use crate::command::tests::{stub, HANGS};

    const TIMED_OUT: &str = "20ms";

    /// The cache's directory, over a git that never finishes.
    fn hung(c: &Cache) -> (file_system::Rooted, GitRemotes) {
        let (dir, git) = stub(HANGS);
        let env = crate::fixtures::env();
        let cwd = env.cwd().expect("a working directory");
        let fs = Arc::new(Os::new(os::host(), &cwd).expect("the filesystem"));
        (
            dir,
            GitRemotes::new(fs, c.dir.root().to_path_buf(), env).with_git(git),
        )
    }

    /// A clone whose git hangs fails at the limit and leaves no partial clone.
    #[test]
    fn a_clone_that_hangs_fails_and_leaves_nothing_behind() {
        if !runs_scripts() {
            return;
        }
        let origin = Origin::new();
        demo(&origin);
        let c = cache();
        let (_stub, remotes) = hung(&c);
        let why = remotes.ensure(&repo(&origin.url())).unwrap_err();
        assert_eq!(
            why.to_string(),
            format!("remote-git-timed-out label=clone limit={TIMED_OUT}")
        );
        let dir = remotes.clone_dir(&repo(&origin.url()));
        assert!(
            !exists(&dir),
            "a partial clone was left at {}",
            dir.display()
        );
    }

    /// A fetch whose git hangs fails at the limit and the existing clone stays readable.
    #[test]
    fn a_fetch_that_hangs_fails_and_the_clone_stays_readable() {
        if !runs_scripts() {
            return;
        }
        let origin = Origin::new();
        demo(&origin);
        let c = cache();
        c.remotes.ensure(&repo(&origin.url())).unwrap();
        let (_stub, remotes) = hung(&c);
        let why = remotes.refresh(&repo(&origin.url())).unwrap_err();
        assert_eq!(
            why.to_string(),
            format!("remote-git-timed-out label=fetch limit={TIMED_OUT}")
        );
        assert!(c.remotes.tags(&repo(&origin.url())).is_ok());
    }

    /// When git hangs on a directory, the answer is a timeout, not "no repository here".
    #[test]
    fn a_directory_whose_git_hangs_is_not_called_repository_free() {
        if !runs_scripts() {
            return;
        }
        let origin = Origin::new();
        let c = cache();
        let (_stub, remotes) = hung(&c);
        let why = remotes
            .local_repository(&origin.work.display().to_string())
            .unwrap_err();
        assert_eq!(
            why.to_string(),
            format!("remote-git-timed-out label=rev-parse limit={TIMED_OUT}")
        );
    }

    /// A read whose git hangs fails at the limit instead of being taken as an answer about the repository.
    #[test]
    fn a_read_whose_git_hangs_fails_at_the_limit() {
        if !runs_scripts() {
            return;
        }
        let origin = Origin::new();
        demo(&origin);
        let c = cache();
        c.remotes.ensure(&repo(&origin.url())).unwrap();
        let (_stub, remotes) = hung(&c);
        let why = remotes.tags(&repo(&origin.url())).unwrap_err();
        assert_eq!(
            why.to_string(),
            format!("remote-git-timed-out label=tag limit={TIMED_OUT}")
        );
    }

    /// A publish whose git hangs fails at the limit and clears its working clone.
    #[test]
    fn a_publish_whose_git_hangs_fails_and_clears_its_working_clone() {
        if !runs_scripts() {
            return;
        }
        let origin = Origin::new();
        demo(&origin);
        let c = cache();
        let (_stub, remotes) = hung(&c);
        let files = BTreeMap::from([("a.txt".to_string(), b"a".to_vec())]);
        let why = remotes
            .publish(&repo(&origin.url()), &files, &none(), "msg")
            .unwrap_err();
        assert_eq!(
            why.to_string(),
            format!("remote-git-timed-out label=clone limit={TIMED_OUT}")
        );
        let left = names(c.dir.root());
        assert!(left.is_empty(), "{left:?}");
    }
}
