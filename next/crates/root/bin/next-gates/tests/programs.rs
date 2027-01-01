//! Check 5, an agent program stays in its adapter. The fixtures break it and are seen red; the real tree is held to its exceptions.

mod support;

use std::collections::BTreeMap;

use next_gates::handlers::Source;
use next_gates::programs::{findings, THE_DESCRIPTION, THE_ONE_LIST};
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
    assert_eq!(found.len(), 6, "{found:#?}");
    assert_eq!(
        found.get(&format!("{CORE}: const CLAUDE_MODEL: u8 = 1;")),
        Some(&"names a program (`claude`)".to_owned())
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
        (THE_ONE_LIST[0], violating),
        (THE_ONE_LIST[1], "engine-claude.workspace = true\n"),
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

/// An adapter of the driven side is no adapter of a program: what names a program there is a finding, as anywhere else.
#[test]
fn a_driven_adapter_that_names_a_program_is_a_finding() {
    let found = run(&[(
        "next/crates/adapters/driven/worker-host/src/lib.rs",
        "const A: &str = \"claude\";\n",
    )]);
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn a_manifest_that_depends_on_a_program_is_a_finding() {
    let found = run(&[(
        "next/crates/core/domain/x/Cargo.toml",
        "[dependencies]\nengine-claude.workspace = true\n",
    )]);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        ["next/crates/core/domain/x/Cargo.toml: engine-claude.workspace = true"]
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
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        [&format!(
            "{CORE}: fn b() -> &'static str {{ \"opencode\" }}"
        )]
    );
}

#[test]
fn the_one_list_is_there() {
    let fs = tree::fs().expect("fs");
    for file in THE_ONE_LIST {
        assert!(
            fs.read_to_string(&tree::root().join(file)).is_ok(),
            "{file} is the root's one list of adapters, or its manifest, and is not there"
        );
    }
}

/// The description of an agent program stands in a crate of today's workspace, and it is read as the rest is: a program named in its code
/// is a finding, and the tree's own files of it are among those the check reads.
#[test]
fn the_description_of_a_program_is_read_too() {
    let found = run(&[(THE_DESCRIPTION[0], "pub const A: &str = \"claude\";\n")]);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fs = tree::fs().expect("fs");
    let read: Vec<String> = tree::program_files(fs.as_ref())
        .expect("files")
        .into_iter()
        .map(|file| file.path)
        .collect();
    for file in THE_DESCRIPTION {
        assert!(read.iter().any(|path| path == file), "{file} is not read");
    }
}
