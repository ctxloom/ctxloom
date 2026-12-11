//! The places the ports name: pure functions of their parts.

use std::path::Path;

use super::{checkout_project, legacy_worktrees_root, session_worktrees, worktrees_root};

/// Owner ruling 2026-11-12 (Q1): a project's checkouts live under ctxloom's
/// home, one directory per session, outside the project; owner ruling
/// 2026-12-09: inside the project's own entry, so everything of a project is
/// in one place and one rename moves it.
#[test]
fn a_sessions_checkouts_are_in_the_projects_entry_by_harp() {
    let home = Path::new("/h/.ctxloom");
    assert_eq!(
        worktrees_root(home, "calm-otter"),
        Path::new("/h/.ctxloom/projects/calm-otter/worktrees")
    );
    assert_eq!(
        session_worktrees(home, "calm-otter", "amber-swift-owl"),
        Path::new("/h/.ctxloom/projects/calm-otter/worktrees/amber-swift-owl")
    );
}

/// Where checkouts were kept before they moved into the project's entry:
/// what the daemon-start move empties.
#[test]
fn the_legacy_checkouts_root_is_the_homes_worktrees_by_project() {
    assert_eq!(
        legacy_worktrees_root(Path::new("/h/.ctxloom"), "calm-otter"),
        Path::new("/h/.ctxloom/worktrees/calm-otter")
    );
}

/// A checkout of ctxloom's is one inside any project's worktrees, or inside
/// the legacy root a move has not emptied yet, and it names its project;
/// nothing else in the home is one, nor is either checkouts directory itself.
#[test]
fn a_checkout_names_its_project_in_its_entry_or_under_the_legacy_root() {
    let home = Path::new("/h/.ctxloom");
    let ours = [
        "/h/.ctxloom/projects/calm-otter/worktrees/amber-swift-owl/dev",
        "/h/.ctxloom/projects/calm-otter/worktrees/amber-swift-owl",
        "/h/.ctxloom/worktrees/calm-otter/amber-swift-owl/dev",
        "/h/.ctxloom/worktrees/calm-otter/amber-swift-owl",
    ];
    for path in ours {
        assert_eq!(
            checkout_project(home, Path::new(path)).as_deref(),
            Some("calm-otter"),
            "{path}"
        );
    }
    let theirs = [
        "/h/.ctxloom/projects/calm-otter/worktrees",
        "/h/.ctxloom/projects/calm-otter/sessions/amber-swift-owl",
        "/h/.ctxloom/projects/calm-otter/worktreesx/a",
        "/h/.ctxloom/projects/calm-otter",
        "/h/.ctxloom/projects/worktrees",
        "/h/.ctxloom/worktrees/calm-otter",
        "/h/.ctxloom/worktrees",
        "/h/.ctxloom",
        "/elsewhere/projects/calm-otter/worktrees/a",
        "/elsewhere/worktrees/calm-otter/a",
    ];
    for path in theirs {
        assert_eq!(checkout_project(home, Path::new(path)), None, "{path}");
    }
}

/// The state directory (`~/.ctxloom` on a default install) is `home`: the
/// doc comments name `<home>/worktrees`, never `<home>/.ctxloom/worktrees`.
#[test]
fn the_scratch_root_and_launch_lock_doc_comments_name_the_right_directory() {
    let source = include_str!("lib.rs");
    assert!(
        !source.contains("<home>/.ctxloom"),
        "a doc comment is one level too deep"
    );
}
