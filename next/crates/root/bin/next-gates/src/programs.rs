//! Check 5, an agent program stays in its adapter: the adapter of a program is its engine crate of today's workspace (`engine-claude`),
//! outside `next/crates`. Outside the composition root's one list of adapters, tests and docs, no code of `next/crates` names a program or what is a program's own (`claude`, `CLAUDE_`, `.claude`, `opencode`, `anthropic`, the
//! crate `engine_claude`). Strings and identifiers count; comments do not (a comment says what the code does, and holds no behaviour).
//!
//! What is not code of the program: a file `*.test.rs`, a folder `tests`, the part of a file from its `#[cfg(test)]` on, the crate that
//! drives the acceptance scenarios, and the manifests' `[dev-dependencies]`. The one list is a file: [`THE_ONE_LIST`], with the manifest
//! of the root that has to name the adapters' crates. The description of a program ([`THE_DESCRIPTION`]) is read as well.

use std::collections::BTreeMap;

use crate::handlers::Source;
use crate::scan::{balanced, blank, blank_comments};

/// The words that are a program's own, in any case.
pub const WORDS: [&str; 3] = ["claude", "opencode", "anthropic"];

/// The composition root's one place that lists the adapters, and the manifest that depends on them.
pub const THE_ONE_LIST: [&str; 2] = [
    "next/crates/root/bin/ctxloom-next/src/programs.rs",
    "next/crates/root/bin/ctxloom-next/Cargo.toml",
];

/// The files of the one description of an agent program, in `engine-ports` of today's workspace: they name no program, and are read by
/// this check as the code of `next/crates` is. (`engine-ports` also holds what the engines declare, which does name them; those files
/// are not the description and are not here.)
pub const THE_DESCRIPTION: [&str; 5] = [
    "crates/core/ports/engine-ports/src/agent_program.rs",
    "crates/core/ports/engine-ports/src/conversation.rs",
    "crates/core/ports/engine-ports/src/mode.rs",
    "crates/core/ports/engine-ports/src/model.rs",
    "crates/core/ports/engine-ports/src/fake_program.rs",
];

/// Whether a file is not code that the check reads: the one list, a test, the acceptance driver or the gates. No crate of `next/crates`
/// is an adapter of a program any more: a driven adapter is read like the rest.
fn outside(path: &str) -> bool {
    path.starts_with("next/crates/root/bin/next-acceptance/")
        || path.starts_with("next/crates/root/bin/next-gates/")
        || THE_ONE_LIST.contains(&path)
        || path.ends_with(".test.rs")
        || path.split('/').any(|part| part == "tests")
}

/// The code of a Rust file that the check reads: comments blanked, and no item that is `#[cfg(test)]` (a module of tests, or a function
/// that only a test has).
fn code_of(text: &str) -> String {
    let code = blank_comments(text);
    // Where a brace closes is found in the text with its strings blanked as well: a brace in a string closes nothing.
    let shape = blank(text);
    let mut kept = String::new();
    let mut from = 0;
    while let Some(found) = code[from..].find("#[cfg(test)]") {
        let start = from + found;
        kept.push_str(&code[from..start]);
        let after = start + "#[cfg(test)]".len();
        let end = match shape[after..].find(['{', ';']) {
            Some(open) if shape.as_bytes()[after + open] == b'{' => balanced(&shape, after + open)
                .map_or(code.len(), |block| after + open + block.len()),
            Some(semicolon) => after + semicolon + 1,
            None => code.len(),
        };
        // The lines stay, so that a line of what is read keeps its number.
        kept.extend(
            code[start..end]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' }),
        );
        from = end;
    }
    kept.push_str(&code[from..]);
    kept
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

/// The findings, by key (`<file>: <the line, trimmed>`: a line that moves is the same finding) with the word that stands there. `files` are the `.rs` files and the `Cargo.toml` of
/// `next/crates`, by path from the repository's root.
pub fn findings(files: &[Source]) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for file in files.iter().filter(|file| !outside(&file.path)) {
        let code = if file.path.ends_with(".rs") {
            code_of(&file.text)
        } else {
            manifest_of(&file.text)
        };
        for line in code.lines() {
            let lower = line.to_ascii_lowercase();
            if let Some(word) = WORDS.iter().find(|word| lower.contains(*word)) {
                found.insert(
                    format!("{}: {}", file.path, line.trim()),
                    format!("names a program (`{word}`)"),
                );
            }
        }
    }
    found
}
