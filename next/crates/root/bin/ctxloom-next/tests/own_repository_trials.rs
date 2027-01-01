//! Trials of the design "a contained agent has a repository of its own", in the box's image on a real podman, without a network. They
//! stay as tests: what the design rests on is what git 2.47 and podman do, and a newer one may do otherwise.
//!
//! `NEXT_REAL_CONTAINERS_HOME=/dir just next-test -p ctxloom-next --run-ignored only --no-capture -E 'binary(own_repository_trials)'`
//!
//! `/dir/home` holds the podman storage with `localhost/ctxloom-next-base:own`. What a test makes carries the label of its owner alone.
//! The big project (20,000 files, 20,000 commits) is made once, in `/dir/big-project`, and kept there.
#![allow(
    clippy::disallowed_methods,
    reason = "a trial of real programs: it runs git and podman and reads and writes its own directories"
)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;

const IMAGE: &str = "localhost/ctxloom-next-base:own";
const LABEL: &str = "io.ctxloom.next.owner";

/// What a trial on the kept big project leaves in it (a worktree, a branch, a ref) is taken away, before the trial and after it.
struct Tidy {
    project: PathBuf,
    trees: PathBuf,
}

impl Tidy {
    fn new(project: &Path, trees: PathBuf) -> Tidy {
        let tidy = Tidy {
            project: project.to_path_buf(),
            trees,
        };
        tidy.clear();
        tidy
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.trees);
        git_in(&self.project, &["worktree", "prune"]);
        git_in(&self.project, &["branch", "-D", "ctxloom/otter"]);
        git_in(
            &self.project,
            &["update-ref", "-d", "refs/ctxloom/in/otter"],
        );
    }
}

impl Drop for Tidy {
    fn drop(&mut self) {
        self.clear();
    }
}

fn images() -> Option<PathBuf> {
    std::env::var_os("NEXT_REAL_CONTAINERS_HOME").map(PathBuf::from)
}

fn git_in(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "user.name=Ada",
            "-c",
            "user.email=ada@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_in(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A directory of the trial, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new(what: &str) -> Dir {
        let at = std::env::temp_dir().join(format!("own-repo-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a directory");
        Dir(at)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The project, its worktree `trees/otter` on the branch `ctxloom/otter`, and the box's own repository `boxes/otter/repository` that
/// borrows the project's objects, with the project's refs packed in, its HEAD on the branch and a copy of the worktree's index.
struct Setup {
    root: PathBuf,
}

impl Setup {
    fn project(&self) -> PathBuf {
        self.root.join("proj")
    }
    fn tree(&self) -> PathBuf {
        self.root.join("trees/otter")
    }
    fn repository(&self) -> PathBuf {
        self.root.join("boxes/otter/repository")
    }
    fn gitfile(&self) -> PathBuf {
        self.root.join("boxes/otter/gitfile")
    }
}

fn make_repository(s: &Setup) {
    let (proj, repo) = (s.project(), s.repository());
    std::fs::create_dir_all(s.root.join("trees")).expect("trees");
    git(
        &proj,
        &[
            "worktree",
            "add",
            "-q",
            s.tree().to_str().unwrap(),
            "-b",
            "ctxloom/otter",
        ],
    );
    std::fs::create_dir_all(repo.parent().unwrap()).expect("boxes");
    git(
        s.root.as_path(),
        &["init", "-q", "--bare", repo.to_str().unwrap()],
    );
    git(&repo, &["config", "core.bare", "false"]);
    std::fs::write(
        repo.join("objects/info/alternates"),
        format!("{}\n", proj.join(".git/objects").display()),
    )
    .expect("alternates");
    let refs = git(
        &proj,
        &["for-each-ref", "--format=%(objectname) %(refname)"],
    );
    std::fs::write(
        repo.join("packed-refs"),
        format!("# pack-refs with: peeled fully-peeled sorted \n{refs}\n"),
    )
    .expect("packed-refs");
    std::fs::write(repo.join("HEAD"), "ref: refs/heads/ctxloom/otter\n").expect("HEAD");
    let index = proj.join(".git/worktrees/otter/index");
    if index.exists() {
        std::fs::copy(index, repo.join("index")).expect("the index");
    }
    std::fs::write(s.gitfile(), format!("gitdir: {}\n", repo.display())).expect("gitfile");
}

/// A small project with two commits and a branch.
fn small(root: &Path) -> Setup {
    let s = Setup {
        root: root.to_path_buf(),
    };
    std::fs::create_dir_all(s.project()).expect("project");
    git(&s.project(), &["init", "-q", "-b", "main"]);
    std::fs::write(s.project().join("a"), "a\n").expect("a");
    git(&s.project(), &["add", "a"]);
    git(&s.project(), &["commit", "-qm", "one"]);
    git(&s.project(), &["branch", "other"]);
    std::fs::write(s.project().join("b"), "b\n").expect("b");
    git(&s.project(), &["add", "b"]);
    git(&s.project(), &["commit", "-qm", "two"]);
    make_repository(&s);
    s
}

fn podman(images: &Path) -> Command {
    let mut c = Command::new("podman");
    c.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", images.join("home"))
        .env(
            "XDG_RUNTIME_DIR",
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
        );
    c
}

/// `script` in the first box: as `args.rs::create_agent` makes one (no network, nothing added, the image read-only, the user's own
/// number), with the tree writable, the project's version control read-only as a whole, the box's repository writable, and the gitfile
/// over the tree's `.git`.
fn in_box(images: &Path, s: &Setup, script: &str) -> Output {
    let volume = |outside: &Path, inside: &Path, mode: &str| {
        format!("--volume={}:{}:{mode}", outside.display(), inside.display())
    };
    podman(images)
        .args(["run", "--rm", "--network=none", "--cap-drop=ALL"])
        .args([
            "--security-opt=no-new-privileges",
            "--read-only",
            "--tmpfs=/tmp:rw",
        ])
        .args(["--userns=keep-id", "--http-proxy=false", "--env-host=false"])
        .arg(format!("--label={LABEL}=leaf-trial"))
        .args(["-e", "HOME=/tmp", "-e", "GIT_CONFIG_GLOBAL=/dev/null"])
        .arg(volume(&s.tree(), &s.tree(), "rw"))
        .arg(volume(
            &s.project().join(".git"),
            &s.project().join(".git"),
            "ro",
        ))
        .arg(volume(&s.gitfile(), &s.tree().join(".git"), "ro"))
        .arg(volume(&s.repository(), &s.repository(), "rw"))
        .arg(format!("--workdir={}", s.tree().display()))
        .arg(IMAGE)
        .args(["sh", "-c", script])
        .output()
        .expect("podman")
}

/// `script` in the second box: the same image, no network, no worktree and no token, the box's repository and the project's version
/// control read-only, and git told where the repository is. What it writes on its standard output is the stream that ctxloom reads.
fn in_second_box(images: &Path, s: &Setup, script: &str) -> Output {
    let volume = |outside: &Path, mode: &str| {
        format!(
            "--volume={}:{}:{mode}",
            outside.display(),
            outside.display()
        )
    };
    podman(images)
        .args(["run", "--rm", "--network=none", "--cap-drop=ALL"])
        .args([
            "--security-opt=no-new-privileges",
            "--read-only",
            "--tmpfs=/tmp:rw,size=64m",
        ])
        .args(["--userns=keep-id", "--http-proxy=false", "--env-host=false"])
        .arg(format!("--label={LABEL}=leaf-trial"))
        .args(["-e", "HOME=/tmp", "-e", "GIT_CONFIG_GLOBAL=/dev/null"])
        .arg(format!("-e=GIT_DIR={}", s.repository().display()))
        .arg(volume(&s.project().join(".git"), "ro"))
        .arg(volume(&s.repository(), "ro"))
        .arg(IMAGE)
        .args(["sh", "-c", script])
        .output()
        .expect("podman")
}

fn has_image(images: &Path) -> bool {
    podman(images)
        .args(["image", "exists", IMAGE])
        .status()
        .is_ok_and(|s| s.success())
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Everything in a directory, as its paths and sizes: what a run may not change.
fn listing(dir: &Path) -> String {
    let out = Command::new("find")
        .arg(dir)
        .args(["-printf", "%p %s %T@\\n"])
        .output()
        .expect("find");
    let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines.join("\n")
}

const IDENT: &str = "-c user.name=Ada -c user.email=ada@example.invalid -c commit.gpgsign=false";

#[test]
#[ignore = "needs podman and the base image: NEXT_REAL_CONTAINERS_HOME"]
fn real_inside_the_box_switch_merge_rebase_stash_and_worktree_add_work_on_the_boxes_own_repository_and_leave_the_project_as_it_was(
) {
    let Some(images) = images() else { return };
    if !has_image(&images) {
        return;
    }
    let dir = Dir::new("inside");
    let s = small(&dir.0);
    let before = listing(&s.project().join(".git"));
    let script = format!(
        "set -e; g='git {IDENT}'; \
         $g switch -q -c topic; echo t > t; $g add t; $g commit -qm topic; \
         $g switch -q ctxloom/otter; echo o > o; $g add o; $g commit -qm own; \
         $g merge -q --no-edit topic; \
         $g switch -q -c side main; echo s > s; $g add s; $g commit -qm side; \
         $g rebase -q ctxloom/otter; \
         echo dirty >> a; $g stash -q; $g stash list | grep -q stash; $g stash pop -q; \
         $g worktree add -q inner -b inner; test -f inner/a; \
         $g branch -D topic; $g gc -q; $g config demo.x y; $g fsck --no-dangling; \
         $g log --oneline side | wc -l"
    );
    let out = in_box(&images, &s, &script);
    assert!(out.status.success(), "{}", said(&out));
    assert_eq!(
        listing(&s.project().join(".git")),
        before,
        "the project's version control is as it was: read-only as a whole"
    );
    // Outside, the box's commits are in the box's repository and nowhere in the project.
    assert!(git(&s.repository(), &["branch", "--list", "topic", "side"]).contains("side"));
    assert_eq!(git(&s.project(), &["branch", "--list", "side"]), "");
}

/// A bundle of `branch` of `repo`, with an object that a tree names as `.git`: what fsck refuses.
fn planted_bundle(repo: &Path, into: &Path) {
    let blob = git(repo, &["hash-object", "-w", "--stdin"]);
    let _ = blob;
    let blob_id = {
        let mut child = Command::new("git")
            .args(["hash-object", "-w", "--stdin"])
            .current_dir(repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("git");
        child.stdin.take().unwrap().write_all(b"planted\n").unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    // A tree by hand: mode, name, a NUL and the id's twenty bytes.
    let mut tree = b"100644 .git\0".to_vec();
    tree.extend((0..20).map(|i| u8::from_str_radix(&blob_id[2 * i..2 * i + 2], 16).unwrap()));
    let mut child = Command::new("git")
        .args(["hash-object", "-w", "-t", "tree", "--literally", "--stdin"])
        .current_dir(repo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("git");
    child.stdin.take().unwrap().write_all(&tree).unwrap();
    let tree_id = String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout)
        .trim()
        .to_owned();
    let commit = git(repo, &["commit-tree", &tree_id, "-m", "planted"]);
    git(repo, &["update-ref", "refs/heads/planted", &commit]);
    git(
        repo,
        &[
            "bundle",
            "create",
            into.to_str().unwrap(),
            "refs/heads/planted",
        ],
    );
}

#[test]
#[ignore = "needs git: NEXT_REAL_CONTAINERS_HOME"]
fn real_the_installed_git_checks_a_bundle_that_it_fetches_and_a_planted_one_is_refused_only_with_the_check_on(
) {
    if images().is_none() {
        return;
    }
    let dir = Dir::new("bundle");
    let s = small(&dir.0);
    let bundle = dir.0.join("planted.bundle");
    let scratch = dir.0.join("maker");
    std::fs::create_dir_all(&scratch).unwrap();
    git(&scratch, &["init", "-q", "-b", "main"]);
    planted_bundle(&scratch, &bundle);
    let fetch = |check: bool| {
        let target = dir.0.join(format!("target-{check}"));
        git(&dir.0, &["init", "-q", "--bare", target.to_str().unwrap()]);
        let mut args = vec!["-c"];
        let setting = format!("fetch.fsckObjects={check}");
        args.push(&setting);
        args.extend(["-c", "transfer.fsckObjects=false"]);
        let setting2 = format!("transfer.fsckObjects={check}");
        args[3] = &setting2;
        args.extend([
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            bundle.to_str().unwrap(),
            "refs/heads/planted:refs/ctxloom/in/otter",
        ]);
        git_in(&target, &args)
    };
    let without = fetch(false);
    assert!(
        without.status.success(),
        "without the check the planted tree comes in: {}",
        said(&without)
    );
    let with = fetch(true);
    assert!(
        !with.status.success(),
        "with the check on the installed git must refuse a tree with `.git` in it: {}",
        said(&with)
    );
    let _ = s;
}

/// The big made-up project, 20,000 files of about 8 KB and 20,000 commits that change three files each, with branches and tags: made once
/// by `git fast-import` from a fixed sequence, and kept in `/dir/big-project`.
fn big_project(images: &Path) -> PathBuf {
    let at = images.join("big-project");
    if at.join("done").exists() {
        return at;
    }
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(&at).expect("a directory");
    git(&at, &["init", "-q", "-b", "main"]);
    let mut child = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(&at)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .spawn()
        .expect("fast-import");
    let mut out = std::io::BufWriter::new(child.stdin.take().unwrap());
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let body = |next: &mut dyn FnMut() -> u64| -> Vec<u8> {
        let mut v = Vec::with_capacity(8200);
        for i in 0..8100 {
            v.push(if i % 77 == 76 {
                b'\n'
            } else {
                alphabet[(next() % 64) as usize]
            });
        }
        v.push(b'\n');
        v
    };
    let (files, commits) = (20_000u64, 20_000u64);
    for c in 0..commits {
        write!(
            out,
            "commit refs/heads/main\ncommitter Ada <ada@example.invalid> {} +0000\ndata 8\nchange {}\n",
            1_700_000_000 + c * 60,
            c % 10
        )
        .unwrap();
        let picks: Vec<u64> = if c == 0 {
            (0..files).collect()
        } else {
            (0..3).map(|_| next() % files).collect()
        };
        for i in picks {
            let data = body(&mut next);
            write!(
                out,
                "M 100644 inline d{}/e{}/f{i}.txt\ndata {}\n",
                i % 40,
                i % 400,
                data.len()
            )
            .unwrap();
            out.write_all(&data).unwrap();
            out.write_all(b"\n").unwrap();
        }
        if c % 100 == 0 {
            write!(out, "reset refs/tags/t{c}\nfrom refs/heads/main\n\n").unwrap();
        }
        if c % 200 == 0 {
            write!(out, "reset refs/heads/b{c}\nfrom refs/heads/main\n\n").unwrap();
        }
    }
    out.flush().unwrap();
    drop(out);
    assert!(child.wait().unwrap().success());
    git(&at, &["reset", "-q", "--hard", "main"]);
    git(&at, &["gc", "-q"]);
    std::fs::write(at.join("done"), "").unwrap();
    at
}

#[test]
#[ignore = "needs podman, the base image and the big made-up project: NEXT_REAL_CONTAINERS_HOME"]
#[allow(
    clippy::too_many_lines,
    reason = "one measured sequence, each step timed in turn"
)]
fn real_the_quarantine_of_a_bundle_with_the_big_project_costs_less_than_two_seconds() {
    let Some(images) = images() else { return };
    if !has_image(&images) {
        return;
    }
    let dir = Dir::new("quarantine");
    let project = big_project(&images);
    // The trial works on a copy of the refs only: the big project's own objects are borrowed, and nothing in it but the new refs changes.
    let s = Setup {
        root: dir.0.clone(),
    };
    std::fs::create_dir_all(&dir.0).unwrap();
    std::os::unix::fs::symlink(&project, s.project()).unwrap();
    let _tidy = Tidy::new(&project, s.tree().parent().unwrap().to_path_buf());
    let began = Instant::now();
    make_repository(&s);
    let made = began.elapsed();
    let tip = git(&s.project(), &["rev-parse", "ctxloom/otter"]);
    // The first box makes the commit; what it costs is no part of the bring-in.
    let began = Instant::now();
    let committed = in_box(
        &images,
        &s,
        &format!("set -e; g='git {IDENT}'; echo new > n_$$.txt; $g add .; $g commit -qm inside"),
    );
    let first_box = began.elapsed();
    assert!(committed.status.success(), "{}", said(&committed));
    // The second box alone: no network, no worktree, the box's repository and the project's version control read-only.
    let began = Instant::now();
    let bundled = in_second_box(
        &images,
        &s,
        &format!("set -e; git bundle create - refs/heads/ctxloom/otter --not {tip}"),
    );
    let second_box = began.elapsed();
    assert!(bundled.status.success(), "{}", said(&bundled));
    let bundle = dir.0.join("out.bundle");
    std::fs::write(&bundle, &bundled.stdout).unwrap();
    // The quarantine: an empty repository of ctxloom's own that borrows the project's objects and knows its refs.
    let began = Instant::now();
    let quarantine = dir.0.join("quarantine");
    git(
        &dir.0,
        &["init", "-q", "--bare", quarantine.to_str().unwrap()],
    );
    std::fs::write(
        quarantine.join("objects/info/alternates"),
        format!("{}\n", s.project().join(".git/objects").display()),
    )
    .unwrap();
    let refs = git(
        &s.project(),
        &["for-each-ref", "--format=%(objectname) %(refname)"],
    );
    std::fs::write(
        quarantine.join("packed-refs"),
        format!("# pack-refs with: peeled fully-peeled sorted \n{refs}\n"),
    )
    .unwrap();
    git(
        &quarantine,
        &[
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "transfer.fsckObjects=true",
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            bundle.to_str().unwrap(),
            "refs/heads/ctxloom/otter:refs/ctxloom/in/otter",
        ],
    );
    let quarantined = began.elapsed();
    let began = Instant::now();
    git(
        &s.project(),
        &[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            quarantine.to_str().unwrap(),
            "refs/ctxloom/in/otter:refs/ctxloom/in/otter",
        ],
    );
    let brought = began.elapsed();
    eprintln!(
        "MEASURES: repository {made:?}, first box with its commit {first_box:?}, second box alone {second_box:?}, quarantine fetch {quarantined:?}, fetch into the project {brought:?}"
    );
    assert!(
        quarantined + brought < std::time::Duration::from_secs(2),
        "the quarantine costs {:?}",
        quarantined + brought
    );
    assert_eq!(
        git(
            &s.project(),
            &[
                "rev-list",
                "--count",
                "refs/ctxloom/in/otter",
                "--not",
                &tip
            ]
        ),
        "1"
    );
}
