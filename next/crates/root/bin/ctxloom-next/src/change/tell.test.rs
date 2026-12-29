//! The listing of a library: what a record follows, and nothing of what it does not.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(path: &Path, text: &str) {
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

#[test]
fn test_the_listing_has_the_bundles_and_the_configuration_with_their_ids_and_nothing_else() {
    let dir = TestDir::new("change-tell-listing");
    let tree = dir.path().join(".ctxloom");
    put(&tree.join("config.yaml"), "agents: {}\n");
    put(
        &tree.join("content/bundles/v2/house/fragments/rules.md"),
        "R\n",
    );
    put(&tree.join("state/locks/write.lock"), "");
    put(&tree.join("cache/x"), "x");
    put(&tree.join("sessions/s"), "s");

    let listed = listing(fs().as_ref(), &tree);

    let paths: Vec<&str> = listed.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        vec!["config.yaml", "content/bundles/v2/house/fragments/rules.md"]
    );
    assert_eq!(listed[1].1, content_id(b"R\n"));
}

#[test]
fn test_a_tree_with_no_library_lists_nothing() {
    let dir = TestDir::new("change-tell-empty");

    assert_eq!(listing(fs().as_ref(), &dir.path().join(".ctxloom")), vec![]);
}
