//! The policy of a git that runs nothing of a project: a repository with a hook, a watcher, a filter, an attribute that names a
//! converter and an external diff, each leaving a mark when it runs; the same repository under plain git, where every mark must
//! appear (or the test proves nothing); and under the contained runner, where none may.
#![allow(
    clippy::disallowed_methods,
    reason = "the test builds repositories and reads them with git itself, and writes the programs that must not run"
)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use process_env::EnvSnapshot;

use super::{Invocation, Runner};
use crate::fixtures::{env, root, runs_scripts};

const MARKS: [&str; 6] = ["clean", "smudge", "textconv", "watcher", "hook", "external"];

fn plain(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_EXTERNAL_DIFF")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    assert!(std::process::Command::new("chmod")
        .args(["755"])
        .arg(path)
        .status()
        .unwrap()
        .success());
}

/// A repository whose every way of running a program of its own is set, and a directory of programs that each write their name
/// to `ran`. Returns the repository, the log and the directory of programs.
fn repository(parent: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let repo = parent.join("repo");
    let spies = parent.join("spies");
    let log = parent.join("ran");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&spies).unwrap();
    for mark in MARKS {
        // A converter gets the file as its input or its argument and hands it on; the others only say that they ran.
        let body = match mark {
            "clean" | "smudge" => format!("echo {mark} >> {}\ncat", log.display()),
            "textconv" => format!("echo {mark} >> {}\ncat \"$1\"", log.display()),
            _ => format!("echo {mark} >> {}", log.display()),
        };
        script(&spies.join(mark), &body);
    }
    let spy = |mark: &str| spies.join(mark).display().to_string();
    plain(&repo, &["init", "--quiet", "--initial-branch=main"]);
    for (key, value) in [
        ("user.name", "alice".to_owned()),
        ("user.email", "alice@example.com".to_owned()),
        ("filter.spy.clean", spy("clean")),
        ("filter.spy.smudge", spy("smudge")),
        ("filter.spy.required", "true".to_owned()),
        ("diff.spy.textconv", spy("textconv")),
        ("core.fsmonitor", spy("watcher")),
    ] {
        plain(&repo, &["config", "--local", key, &value]);
    }
    for hook in ["post-commit", "reference-transaction", "post-checkout"] {
        script(
            &repo.join(".git/hooks").join(hook),
            &format!("echo hook >> {}", log.display()),
        );
    }
    std::fs::write(repo.join(".gitattributes"), "f.txt filter=spy diff=spy\n").unwrap();
    std::fs::write(repo.join("f.txt"), "one\n").unwrap();
    (repo, log, spies)
}

/// Every call that a project's code can ride on, in the order that makes each fire.
fn calls() -> Vec<Vec<&'static str>> {
    vec![
        vec!["hash-object", "f.txt"],
        vec!["status", "--porcelain=v1"],
        vec!["add", "f.txt"],
        vec!["commit", "--quiet", "-m", "one"],
        vec!["worktree", "add", "--quiet", "../wt"],
        vec!["EDIT"],
        vec!["diff", "--no-ext-diff"],
        // Last: the bare diff, which plain git runs the external program for.
        vec!["diff"],
    ]
}

fn marks_in(log: &Path) -> Vec<String> {
    let mut seen: Vec<String> = std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    seen.sort();
    seen.dedup();
    seen
}

/// The caller's environment, with a variable that names an external diff.
fn env_with_external_diff(spies: &Path) -> EnvSnapshot {
    let base = env();
    EnvSnapshot::from_parts(
        base.flavor(),
        base.cwd(),
        base.temp_dir().to_owned(),
        base.vars()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .chain([(
                "GIT_EXTERNAL_DIFF".into(),
                spies.join("external").into_os_string(),
            )]),
    )
}

/// The runner of the test.
fn runner(spies: &Path) -> Runner {
    Runner::new(
        "git",
        Duration::from_secs(30),
        std::sync::Arc::new(env_with_external_diff(spies)),
    )
    .contained()
}

/// Plain git runs every mark of the repository which is what the policy is held against.
#[test]
fn plain_git_runs_every_mark_of_the_repository_which_is_what_the_policy_is_held_against() {
    if !runs_scripts() {
        return;
    }
    let dir = root();
    let (repo, log, _) = repository(dir.root());
    for args in calls() {
        if args[0] == "EDIT" {
            std::fs::write(repo.join("f.txt"), "two\n").unwrap();
            continue;
        }
        let _ = Command::new("git")
            .args(&args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_EXTERNAL_DIFF",
                dir.root().join("spies").join("external"),
            )
            .output();
    }
    let mut want: Vec<String> = MARKS.iter().map(ToString::to_string).collect();
    want.sort();
    assert_eq!(
        marks_in(&log),
        want,
        "a mark that plain git does not leave proves nothing"
    );
}

/// A contained git runs no hook no watcher no filter no converter and no external diff.
#[test]
fn a_contained_git_runs_no_hook_no_watcher_no_filter_no_converter_and_no_external_diff() {
    if !runs_scripts() {
        return;
    }
    let dir = root();
    let (repo, log, spies) = repository(dir.root());
    let runner = runner(&spies);
    for args in calls() {
        if args[0] == "EDIT" {
            std::fs::write(repo.join("f.txt"), "two\n").unwrap();
            continue;
        }
        // Whether the bare diff runs or stops is below; what matters is that nothing ran.
        if args == ["diff"] {
            continue;
        }
        let ran = runner.run(&Invocation::new(Some(&repo), &args));
        assert!(ran.is_ok(), "git {args:?}: {ran:?}");
    }
    // A bare `diff` has no external program to run: some gits ignore the empty setting and show the file's own text, others stop
    // because an empty name is no program. Neither runs anything; the callers that want a diff say `--no-ext-diff`.
    if let Ok(diff) = runner.run(&Invocation::new(Some(&repo), &["diff"])) {
        assert!(
            String::from_utf8_lossy(&diff.stdout).contains("-one"),
            "the diff is the file's own text"
        );
    }
    assert_eq!(marks_in(&log), Vec::<String>::new());
}

/// A contained git hashes the bytes of the file whatever filter the repository names.
#[test]
fn a_contained_git_hashes_the_bytes_of_the_file_whatever_filter_the_repository_names() {
    if !runs_scripts() {
        return;
    }
    let dir = root();
    let (repo, _, spies) = repository(dir.root());
    let raw = plain(&repo, &["hash-object", "--no-filters", "f.txt"]);

    let ran = runner(&spies)
        .run(&Invocation::new(Some(&repo), &["hash-object", "f.txt"]))
        .unwrap();

    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), raw);
}

/// An object that a replacement ref names in place of another is not read in its place: the contained git ignores replacements.
#[test]
fn a_replacement_of_an_object_is_not_read_by_a_contained_git() {
    let dir = root();
    let repo = dir.root().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    plain(&repo, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(repo.join("f.txt"), "protected\n").unwrap();
    plain(&repo, &["add", "f.txt"]);
    plain(
        &repo,
        &[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b",
            "commit",
            "-q",
            "-m",
            "one",
        ],
    );
    let real = plain(&repo, &["rev-parse", "HEAD:f.txt"]);
    std::fs::write(repo.join("other.txt"), "planted\n").unwrap();
    let planted = plain(&repo, &["hash-object", "-w", "other.txt"]);
    plain(&repo, &["replace", &real, &planted]);
    assert_eq!(plain(&repo, &["show", "HEAD:f.txt"]), "planted");
    let ran = Runner::new("git", Duration::from_secs(30), env())
        .contained()
        .run(&Invocation::new(Some(&repo), &["show", "HEAD:f.txt"]))
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "protected");
}
