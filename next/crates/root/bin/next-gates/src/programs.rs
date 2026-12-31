//! Check 5, an agent program stays in its adapter: outside `adapters/driven/**`, the composition root's one list of adapters, tests and
//! docs, no code of `next/crates` names a program or what is a program's own (`claude`, `CLAUDE_`, `.claude`, `opencode`, `anthropic`, the
//! crate `engine_claude`). Strings and identifiers count; comments do not (a comment says what the code does, and holds no behaviour).
//!
//! What is not code of the program: a file `*.test.rs`, a folder `tests`, the part of a file from its `#[cfg(test)]` on, the crate that
//! drives the acceptance scenarios, and the manifests' `[dev-dependencies]`. The one list is a file: [`THE_ONE_LIST`], with the manifest
//! of the root that has to name the adapters' crates.

use std::collections::BTreeMap;

use crate::handlers::Source;
use crate::scan::blank_comments;

/// The words that are a program's own, in any case.
pub const WORDS: [&str; 3] = ["claude", "opencode", "anthropic"];

/// The composition root's one place that lists the adapters, and the manifest that depends on them.
pub const THE_ONE_LIST: [&str; 2] = [
    "next/crates/root/bin/ctxloom-next/src/programs.rs",
    "next/crates/root/bin/ctxloom-next/Cargo.toml",
];

/// Whether a file is not code that the check reads: an adapter of the driven side, the one list, a test, or the acceptance driver.
fn outside(path: &str) -> bool {
    path.starts_with("next/crates/adapters/driven/")
        || path.starts_with("next/crates/root/bin/next-acceptance/")
        || path.starts_with("next/crates/root/bin/next-gates/")
        || THE_ONE_LIST.contains(&path)
        || path.ends_with(".test.rs")
        || path.split('/').any(|part| part == "tests")
}

/// The code of a Rust file that the check reads: comments blanked, and nothing from `#[cfg(test)]` on.
fn code_of(text: &str) -> String {
    let code = blank_comments(text);
    match code.find("#[cfg(test)]") {
        Some(at) => code[..at].to_owned(),
        None => code,
    }
}

/// A manifest without its `[dev-dependencies]` and the comments.
fn manifest_of(text: &str) -> String {
    let mut dev = false;
    let mut kept = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        if line.trim_start().starts_with('[') {
            dev = line.trim().contains("dev-dependencies");
        }
        if !dev {
            kept.push_str(line);
        }
        kept.push('\n');
    }
    kept
}

/// The findings, by key (`<file>:<line>`) with the word that stands there. `files` are the `.rs` files and the `Cargo.toml` of
/// `next/crates`, by path from the repository's root.
pub fn findings(files: &[Source]) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for file in files.iter().filter(|file| !outside(&file.path)) {
        let code = if file.path.ends_with(".rs") {
            code_of(&file.text)
        } else {
            manifest_of(&file.text)
        };
        for (number, line) in code.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            if let Some(word) = WORDS.iter().find(|word| lower.contains(*word)) {
                found.insert(
                    format!("{}:{}", file.path, number + 1),
                    format!("names a program (`{word}`): {}", line.trim()),
                );
            }
        }
    }
    found
}
