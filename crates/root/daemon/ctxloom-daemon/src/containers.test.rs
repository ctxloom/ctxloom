//! The daemon names the store's file and the seal keys' directory to the
//! planner, so a container never sees either.

use std::path::Path;
use std::sync::Arc;

use isolation_ports::{FakeTree, ProjectMaps, RunShape};

use super::mount_selection;

const HOME: &str = "/h/.ctxloom";

#[test]
fn the_stores_file_and_the_seal_keys_directory_are_masked_by_their_owners_names() {
    let tree = FakeTree::new()
        .dir("/h/.git/hooks")
        .dir("/h/.ctxloom")
        .file(&format!("{HOME}/{}", ctxloom_store_sqlite::FILE_NAME), "x")
        .dir(&format!("{HOME}/{}", ctxloom_sealing::KEYS_DIR));
    let planned = mount_selection(Path::new(HOME), Arc::new(tree))
        .check(RunShape::Project { project: "/h" }, ProjectMaps::empty())
        .expect("plan");
    let masked: Vec<&str> = planned.plan.masks.iter().map(|m| m.dst.as_str()).collect();
    assert!(
        masked.contains(&format!("{HOME}/ctxloom.db").as_str()),
        "{masked:?}"
    );
    assert!(
        masked.contains(&format!("{HOME}/keys").as_str()),
        "{masked:?}"
    );
}
