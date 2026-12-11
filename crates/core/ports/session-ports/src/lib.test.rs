use std::path::Path;

use super::{lock_path, session_dir, Held, ProjectDirs, SameDirs};

/// A session's directory lives in the ctxloom home under its project's id, so a
/// moved repository keeps its sessions and nothing agent-writable sits in the
/// repository (owner ruling 2026-12-03, landlock design 8A).
#[test]
fn a_sessions_directory_is_under_its_projects_home_entry() {
    assert_eq!(
        session_dir(Path::new("/h/.ctxloom"), "p-1", "amber-swift-owl"),
        Path::new("/h/.ctxloom/projects/p-1/sessions/amber-swift-owl")
    );
}

/// A session's lock is a sibling of its sessions directory, not inside it: the
/// child's home is writable, and a lock there would be a read-only file under a
/// writable grant.
#[test]
fn a_sessions_lock_is_outside_its_directory() {
    let lock = lock_path(Path::new("/h/.ctxloom"), "p-1", "amber-swift-owl");
    assert_eq!(
        lock,
        Path::new("/h/.ctxloom/projects/p-1/locks/amber-swift-owl.lock")
    );
    assert!(!lock.starts_with(session_dir(
        Path::new("/h/.ctxloom"),
        "p-1",
        "amber-swift-owl"
    )));
}

/// A held session lock debug-renders as "Held" and shows nothing of its guard.
#[test]
fn a_held_session_lock_renders_as_held() {
    assert_eq!(format!("{:?}", Held::new(42_u8)), "Held");
}

/// Where no registry is asked, a project's directories are named by the id
/// given, since nothing moved.
#[test]
fn same_dirs_name_a_projects_directories_by_the_id_given() {
    assert_eq!(SameDirs.dir_of("high-tight-gulf"), "high-tight-gulf");
    assert_eq!(SameDirs.dir_of("old:marker"), "old:marker");
}
