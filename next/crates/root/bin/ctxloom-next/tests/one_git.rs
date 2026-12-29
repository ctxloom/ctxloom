//! One place makes a git call: no code of `next/` (but the test driver, which makes fixtures) starts a program called git itself. Every
//! call goes through `git_cli::Runner`, and the two adapters that make calls (`library-vcs`, `worker-tree`) make their runner the
//! contained one (`Runner::contained`: no hook, watcher, filter, converter, external diff, merge driver, signing or credential program,
//! editor or pager of a project runs), so the one policy cannot be left off by the caller that builds the runner.
#![allow(
    clippy::disallowed_methods,
    reason = "a test reads the program's own source with the standard library"
)]

use std::fs;
use std::path::{Path, PathBuf};

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs")
            && !path.to_string_lossy().ends_with(".test.rs")
            && !path.to_string_lossy().contains("/tests/")
        {
            found.push(path);
        }
    }
}

fn next_sources() -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../crates");
    let mut files = Vec::new();
    sources(&crates, &mut files);
    files
        .into_iter()
        .filter(|p| !p.to_string_lossy().contains("next-acceptance"))
        .collect()
}

#[test]
fn no_code_of_next_starts_git_itself() {
    let outside: Vec<String> = next_sources()
        .iter()
        .filter(|path| {
            let text = fs::read_to_string(path).unwrap();
            ["Command::new(\"git\")", "Spec::new(\"git\")"]
                .iter()
                .any(|call| text.contains(call))
        })
        .map(|p| p.display().to_string())
        .collect();
    assert!(
        outside.is_empty(),
        "these start git themselves: {outside:?}"
    );
}

#[test]
fn the_adapters_that_call_git_make_their_runner_the_contained_one() {
    for (file, needle) in [
        ("library-vcs/src/lib.rs", ".contained()"),
        ("worker-tree/src/lib.rs", "git.contained()"),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../crates/adapters/driven")
            .join(file);
        assert!(
            fs::read_to_string(&path).unwrap().contains(needle),
            "{file} does not make its git runner contained"
        );
    }
}
