//! Check 5, an agent program stays in its adapter. The fixtures break it and are seen red; the real tree is held to its exceptions.

mod support;

use std::collections::BTreeMap;

use next_gates::handlers::Source;
use next_gates::programs::{findings, THE_ONE_LIST};
use next_gates::tree;

fn run(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let sources: Vec<Source> = files
        .iter()
        .map(|(path, text)| Source {
            path: (*path).to_owned(),
            text: (*text).to_owned(),
        })
        .collect();
    findings(&sources)
}

const CORE: &str = "next/crates/core/application/worker-runner/src/body.rs";

#[test]
fn a_string_or_an_identifier_that_names_a_program_outside_its_adapter_is_a_finding() {
    let found = run(&[(
        CORE,
        "fn a() -> &'static str { \"claude-code\" }\nconst CLAUDE_MODEL: u8 = 1;\nuse engine_claude::X;\nlet d = \".claude/commands\";\nfn o() { opencode(); }\nlet k = \"anthropic/alwaysLoad\";\n",
    )]);
    let lines: Vec<_> = found.keys().map(String::as_str).collect();
    assert_eq!(
        lines,
        [
            format!("{CORE}:1"),
            format!("{CORE}:2"),
            format!("{CORE}:3"),
            format!("{CORE}:4"),
            format!("{CORE}:5"),
            format!("{CORE}:6"),
        ]
    );
}

#[test]
fn a_comment_is_not_code() {
    assert!(run(&[(CORE, "// Claude Code's hook\n/* opencode */\nfn a() {}\n")]).is_empty());
}

#[test]
fn what_is_not_code_of_the_program_is_let_alone() {
    let violating = "const A: &str = \"claude\";\n";
    let found = run(&[
        (
            "next/crates/adapters/driven/program-claude/src/lib.rs",
            violating,
        ),
        (THE_ONE_LIST[0], violating),
        (THE_ONE_LIST[1], "program-claude.workspace = true\n"),
        ("next/crates/core/domain/x/src/a.test.rs", violating),
        ("next/crates/core/domain/x/tests/a.rs", violating),
        (
            "next/crates/root/bin/next-acceptance/src/lib.rs",
            violating,
        ),
        (
            "next/crates/core/domain/x/src/lib.rs",
            "fn a() {}\n#[cfg(test)]\nmod t { const A: &str = \"claude\"; }\n",
        ),
        (
            "next/crates/core/domain/x/Cargo.toml",
            "[dependencies]\nserde.workspace = true\n[dev-dependencies]\nengine-claude.workspace = true\n",
        ),
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_manifest_that_depends_on_a_program_is_a_finding() {
    let found = run(&[(
        "next/crates/core/domain/x/Cargo.toml",
        "[dependencies]\nengine-claude.workspace = true\n",
    )]);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        ["next/crates/core/domain/x/Cargo.toml:2"]
    );
}

fn real() -> BTreeMap<String, String> {
    let fs = tree::fs().expect("fs");
    findings(&tree::program_files(fs.as_ref()).expect("files"))
}

#[test]
fn the_tree_holds_to_its_exceptions() {
    support::hold("programs", &real());
}

/// Writes next/gates/programs.exceptions afresh for a person to read.
#[test]
#[ignore = "writes next/gates/programs.exceptions"]
fn write_the_exceptions() {
    support::write("programs", &real());
}

#[test]
fn a_test_function_in_the_middle_of_a_file_does_not_hide_the_code_after_it() {
    let found = run(&[(
        CORE,
        "fn a() {}\n#[cfg(test)]\nfn only_a_test() -> &'static str {\n    \"claude\"\n}\nfn b() -> &'static str { \"opencode\" }\n",
    )]);
    assert_eq!(found.keys().collect::<Vec<_>>(), [&format!("{CORE}:6")]);
}
