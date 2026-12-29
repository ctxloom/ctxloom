//! One place hands an agent program's adapter to the runner: the code of this program names the adapter's crate (`engine_claude`) only
//! under `src/program/`, the composition root's choice by the program's name. Everything else knows the port. Test files
//! (`*.test.rs`) are not code of the program and may name an adapter to test against it.

#![allow(
    clippy::disallowed_methods,
    reason = "a test reads the program's own source with the standard library"
)]

use std::fs;
use std::path::Path;

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs")
            && !path.to_string_lossy().ends_with(".test.rs")
        {
            found.push(path);
        }
    }
}

#[test]
fn the_adapter_of_an_agent_program_is_named_in_one_place_only() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let outside: Vec<String> = files
        .iter()
        .filter(|path| !path.starts_with(src.join("program")))
        .filter(|path| fs::read_to_string(path).unwrap().contains("engine_claude"))
        .map(|path| path.strip_prefix(&src).unwrap().display().to_string())
        .collect();
    assert!(
        outside.is_empty(),
        "these name the adapter outside src/program/: {outside:?}"
    );
}

#[test]
fn the_one_place_is_there() {
    assert!(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/program")
        .is_dir());
}
