//! The host tree over a real filesystem under a temporary root: lstat-wise
//! reads, one level of directory made, never through an absent parent.

use std::ffi::OsStr;

use isolation_ports::{HostTree, TreeKind};

use super::FsHostTree;
use crate::fixtures;

fn tree() -> (file_system::Rooted, FsHostTree) {
    (fixtures::root(), FsHostTree::over(fixtures::fs()))
}

/// Kind reads a path without following links, naming a symlink as a link and an absent path as none.
#[test]
fn kind_names_a_link_and_never_follows_it() {
    let (root, tree) = tree();
    let fs = fixtures::fs();
    let base = root.root();
    fs.create_dir_all(&base.join("real"), os::Mode::from_bits(0o755))
        .unwrap();
    fs.symlink_dir(&base.join("real"), &base.join("link"))
        .unwrap();
    fs.write_atomic(
        &base.join("file"),
        b"x",
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .unwrap();
    assert_eq!(tree.kind(&base.join("real")), Ok(Some(TreeKind::Dir)));
    assert_eq!(tree.kind(&base.join("link")), Ok(Some(TreeKind::Link)));
    assert_eq!(tree.kind(&base.join("file")), Ok(Some(TreeKind::File)));
    assert_eq!(tree.kind(&base.join("nope")), Ok(None));
}

/// Entries lists a single directory level, reporting links as links rather than their targets.
#[test]
fn entries_lists_one_directory_with_links_named() {
    let (root, tree) = tree();
    let fs = fixtures::fs();
    let base = root.root();
    fs.create_dir_all(&base.join("d/sub"), os::Mode::from_bits(0o755))
        .unwrap();
    fs.symlink_dir(&base.join("d/sub"), &base.join("d/link"))
        .unwrap();
    let mut got = tree.entries(&base.join("d")).unwrap();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        got,
        [
            (std::ffi::OsString::from("link"), TreeKind::Link),
            (std::ffi::OsString::from("sub"), TreeKind::Dir),
        ]
    );
}

/// A small file reads, while a link, a directory or an absent path is refused.
#[test]
fn a_small_file_is_read_and_a_link_or_directory_is_refused() {
    let (root, tree) = tree();
    let fs = fixtures::fs();
    let base = root.root();
    fs.create_dir_all(&base.join("real"), os::Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &base.join("f"),
        b"gitdir: x",
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .unwrap();
    fs.symlink_dir(&base.join("real"), &base.join("link"))
        .unwrap();
    assert_eq!(tree.read_small_file(&base.join("f")).unwrap(), b"gitdir: x");
    assert!(tree.read_small_file(&base.join("link")).is_err());
    assert!(tree.read_small_file(&base.join("real")).is_err());
    assert!(tree.read_small_file(&base.join("absent")).is_err());
}

/// Ensure-dir creates one directory under an existing parent.
#[test]
fn ensure_dir_makes_one_level_under_an_existing_parent() {
    let (root, tree) = tree();
    let base = root.root();
    fixtures::fs()
        .create_dir_all(&base.join("p"), os::Mode::from_bits(0o755))
        .unwrap();
    tree.ensure_dir(&base.join("p"), OsStr::new("cache"))
        .unwrap();
    assert_eq!(tree.kind(&base.join("p/cache")), Ok(Some(TreeKind::Dir)));
}

/// Ensure-dir under an absent parent fails and creates nothing.
#[test]
fn ensure_dir_never_makes_a_parent() {
    let (root, tree) = tree();
    let base = root.root();
    let err = tree
        .ensure_dir(&base.join("absent"), OsStr::new("cache"))
        .unwrap_err();
    assert!(err.path.contains("absent"));
    assert_eq!(tree.kind(&base.join("absent")), Ok(None));
}

/// Ensure-dir refuses a parent that is a symlink, so nothing is created through a link.
#[test]
fn ensure_dir_refuses_a_parent_that_is_a_link() {
    let (root, tree) = tree();
    let fs = fixtures::fs();
    let base = root.root();
    fs.create_dir_all(&base.join("real"), os::Mode::from_bits(0o755))
        .unwrap();
    fs.symlink_dir(&base.join("real"), &base.join("link"))
        .unwrap();
    assert!(tree
        .ensure_dir(&base.join("link"), OsStr::new("cache"))
        .is_err());
    assert_eq!(tree.kind(&base.join("real/cache")), Ok(None));
}

/// Ensure-marker writes the project id file, which reads back as the id.
#[test]
fn ensure_marker_writes_the_id_and_reads_it_back() {
    let (root, tree) = tree();
    let base = root.root();
    fixtures::fs()
        .create_dir_all(&base.join("app"), os::Mode::from_bits(0o755))
        .unwrap();
    tree.ensure_marker(&base.join("app"), "calm-otter").unwrap();
    assert_eq!(
        tree.read_small_file(&base.join("app/project-id")).unwrap(),
        b"calm-otter"
    );
}
