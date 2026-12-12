//! A foreign writer's steps: the paths they name and the points they stop at; the flow itself is
//! atomic_writes.feature's.

use super::{after_step, step_path};

/// A foreign file under the project root is named relative to it (any separator style); a sibling sharing the root's name prefix, a home record, or a file with no project is named as it is.
#[test]
fn a_foreign_file_below_the_project_is_named_from_its_root_and_any_other_as_it_is() {
    assert_eq!(step_path("/work/demo", "/work/demo/CLAUDE.md"), "CLAUDE.md");
    assert_eq!(
        step_path("/work/demo/", "/work/demo/out/.claude/settings.json"),
        "out/.claude/settings.json"
    );
    assert_eq!(
        step_path("C:\\work\\demo", "C:\\work\\demo\\out\\CLAUDE.md"),
        "out/CLAUDE.md"
    );
    // A sibling whose name the root's is a prefix of is not below it.
    assert_eq!(
        step_path("/work/demo", "/work/demo-two/CLAUDE.md"),
        "/work/demo-two/CLAUDE.md"
    );
    // The home's record, and any file with no project, as it is.
    assert_eq!(
        step_path("/work/demo", "/home/a/.ctxloom/records/x.claims.yaml"),
        "/home/a/.ctxloom/records/x.claims.yaml"
    );
    assert_eq!(
        step_path("", "/work/demo/CLAUDE.md"),
        "/work/demo/CLAUDE.md"
    );
    assert_eq!(step_path("/work/demo", "/work/demo"), "/work/demo");
}

/// The kill point after a foreign step is named `step-N`, counting from one.
#[test]
fn the_point_after_a_foreign_step_is_named_by_its_place_from_one() {
    assert_eq!(after_step(1), "step-1");
    assert_eq!(after_step(2), "step-2");
}

/// A removal resumed from its intent alone rebuilds the outside-file operation with a keep boundary at the file's own directory or the project root, never above the filesystem root.
#[test]
fn a_removal_resumed_from_its_intent_alone_empties_nothing_above_its_root() {
    let removed = |root: &str, path: &str| match super::removal(root, path) {
        ctxloom_ports::Operation::Outside {
            path,
            bytes,
            executable,
            keep,
        } => {
            assert!(bytes.is_none() && !executable);
            (path, keep)
        }
        other => panic!("not another tool's file: {other:?}"),
    };
    assert_eq!(
        removed("/work/demo/", "out/CLAUDE.md"),
        (
            "/work/demo/out/CLAUDE.md".to_string(),
            "/work/demo".to_string()
        )
    );
    assert_eq!(
        removed("/work/demo", "/home/a/.ctxloom/records/x.claims.yaml"),
        (
            "/home/a/.ctxloom/records/x.claims.yaml".to_string(),
            "/home/a/.ctxloom/records".to_string()
        )
    );
    assert_eq!(
        removed("C:\\work", "C:\\home\\records\\x.yaml"),
        (
            "C:\\home\\records\\x.yaml".to_string(),
            "C:\\home\\records".to_string()
        )
    );
    assert_eq!(
        removed("", "/work/demo/CLAUDE.md"),
        ("/work/demo/CLAUDE.md".to_string(), "/work/demo".to_string())
    );
    // With no project, a path is as the step named it, never put below
    // the filesystem's root.
    assert_eq!(
        removed("", "CLAUDE.md"),
        ("CLAUDE.md".to_string(), String::new())
    );
}
