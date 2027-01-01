//! Taking a tree away by steps from an open directory: what it leaves, and what it never follows.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant directories and links as an agent could, and look at what is left, with the system's own calls"
)]

use std::os::unix::fs::PermissionsExt as _;

use test_dir::TestDir;

use super::remove_tree;

/// A tree with directories that cannot be read, a file in each, and a link to a directory outside it: all of it goes, and what the link
/// names is as it was.
#[test]
fn a_tree_with_unreadable_directories_and_a_link_goes_and_the_link_is_not_followed() {
    let root = TestDir::new("remove-tree");
    let victim = root.path().join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("keep"), "keep").unwrap();
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o500)).unwrap();
    let tree = root.path().join("tree");
    let hidden = tree.join("a/b/hidden");
    std::fs::create_dir_all(&hidden).unwrap();
    std::fs::write(hidden.join("x"), "x").unwrap();
    std::fs::write(tree.join("a/y"), "y").unwrap();
    std::os::unix::fs::symlink(&victim, tree.join("a/link")).unwrap();
    std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::fs::set_permissions(tree.join("a/b"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let ended = remove_tree(&tree);
    let mode = std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o700)).unwrap();
    ended.unwrap();
    assert!(!tree.exists());
    assert_eq!(mode, 0o500, "the link was not followed");
    assert!(victim.join("keep").exists());
}

/// A link where the tree should be is taken away as a link, and what it names stays.
#[test]
fn a_link_in_place_of_the_tree_is_taken_away_and_what_it_names_stays() {
    let root = TestDir::new("remove-tree");
    let other = root.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep"), "keep").unwrap();
    let link = root.path().join("link");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    remove_tree(&link).unwrap();
    assert!(std::fs::symlink_metadata(&link).is_err());
    assert!(other.join("keep").exists());
}

/// What is not there is an error, and nothing else is touched.
#[test]
fn a_tree_that_is_not_there_is_an_error() {
    let root = TestDir::new("remove-tree");
    let error = remove_tree(&root.path().join("nothing")).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}
