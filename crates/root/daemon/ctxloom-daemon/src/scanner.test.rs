//! The daemon's scanner (step 10c U13 rework): a library tree walked and
//! hashed, no git asked, under a temporary root.

use std::time::{Duration, SystemTime};

use ctxloom_ports::LibraryScanner;

use super::{Hashed, TreeScanner};
use crate::fixtures;

/// A scan lists every library file by its tree-relative path with the SHA-256 content id of its
/// bytes, leaves out state, sessions and cache, lists nothing for a bare tree, and asks no git
/// (step 10c U13 rework).
#[test]
fn a_scan_lists_every_library_file_with_its_content_id() {
    let root = fixtures::root();
    let tree = root.root().join(".ctxloom");
    let put = |rel: &str, text: &str| {
        let at = tree.join(rel);
        fixtures::mkdirs(at.parent().unwrap());
        fixtures::put_mode(at, text, 0o644);
    };
    put("config.yaml", "schema_version: 8\n");
    put("content/bundles/v2/demo/bundle.yaml", "name: demo\n");
    put("content/bundles/v2/demo/fragments/a.md", "# A\n");
    put("state/checkout", "brisk-copper-moth\n");
    put("sessions/x/notes.md", "not the library\n");
    let scanner = TreeScanner::new(fixtures::fs());
    let found = scanner.scan(&tree.display().to_string()).unwrap();
    let want: Vec<(String, String)> = [
        ("config.yaml", "schema_version: 8\n"),
        ("content/bundles/v2/demo/bundle.yaml", "name: demo\n"),
        ("content/bundles/v2/demo/fragments/a.md", "# A\n"),
    ]
    .into_iter()
    .map(|(p, t)| (p.to_string(), library_tree::content_id(t.as_bytes())))
    .collect();
    assert_eq!(found.into_iter().collect::<Vec<_>>(), want);
    let ids = scanner
        .content_ids(
            &tree.display().to_string(),
            &["config.yaml", "gone.yaml", "content/bundles/v2/demo"],
        )
        .unwrap();
    assert_eq!(
        ids.keys().collect::<Vec<_>>(),
        ["config.yaml"],
        "a path with no file, or a directory, is absent"
    );
    let empty = root.root().join("bare");
    fixtures::mkdirs(&empty);
    assert!(scanner
        .scan(&empty.display().to_string())
        .unwrap()
        .is_empty());
}

/// A kept hash is reused only for a file whose length and time are unchanged and which was hashed
/// at least the settle time after its change; a racily clean file is hashed again.
#[test]
fn a_hash_is_kept_only_for_a_settled_unchanged_file() {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let kept = Hashed {
        len: 4,
        modified: at,
        at: at + Duration::from_secs(5),
        id: "h".to_string(),
    };
    assert!(kept.reusable(4, at));
    assert!(!kept.reusable(5, at), "its length moved");
    assert!(
        !kept.reusable(4, at + Duration::from_secs(1)),
        "its time moved"
    );
    let racy = Hashed {
        at: at + Duration::from_millis(1_999),
        ..kept.clone()
    };
    assert!(!racy.reusable(4, at), "hashed before it settled");
    let just = Hashed {
        at: at + Duration::from_secs(2),
        ..kept
    };
    assert!(just.reusable(4, at), "settled at exactly SETTLED");
}

/// A file edited after a scan is seen by the next scan, and `forget` drops every hash kept.
#[test]
fn an_edit_is_seen_and_forget_drops_the_memo() {
    let root = fixtures::root();
    let tree = root.root().join(".ctxloom");
    fixtures::mkdirs(&tree);
    fixtures::put_mode(tree.join("config.yaml"), "a\n", 0o644);
    let scanner = TreeScanner::new(fixtures::fs());
    let dir = tree.display().to_string();
    let first = scanner.scan(&dir).unwrap();
    fixtures::put_mode(tree.join("config.yaml"), "a longer one\n", 0o644);
    let second = scanner.scan(&dir).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        second["config.yaml"],
        library_tree::content_id(b"a longer one\n")
    );
    assert!(!scanner.memo.lock().unwrap().is_empty());
    scanner.forget();
    assert!(scanner.memo.lock().unwrap().is_empty());
}

/// A scan never follows a link: links to directories, to the root, loops and to files read as
/// nothing, so one hostile entry cannot hash the disk into the journal or refuse the rest.
#[test]
fn a_scan_skips_every_link_and_still_lists_the_rest() {
    if !fixtures::runs_scripts() {
        return;
    }
    let root = fixtures::root();
    let fs = fixtures::fs();
    let tree = root.root().join(".ctxloom");
    let outside = root.root().join("outside");
    fixtures::mkdirs(&outside);
    fixtures::put_mode(outside.join("secret.md"), "not the library\n", 0o644);
    fixtures::put_mode(outside.join("config.yaml"), "outside config\n", 0o644);
    let bundles = tree.join("content/bundles/v2");
    fixtures::mkdirs(bundles.join("demo"));
    fixtures::put_mode(bundles.join("demo/bundle.yaml"), "name: demo\n", 0o644);
    // A link to a directory outside the tree, one to the root, and a loop.
    fs.symlink_dir(&outside, &bundles.join("escape")).unwrap();
    fs.symlink_dir(std::path::Path::new("/"), &bundles.join("everything"))
        .unwrap();
    fs.symlink_dir(&bundles, &bundles.join("demo/loop"))
        .unwrap();
    // A link to a file.
    fs.symlink_dir(&outside.join("config.yaml"), &tree.join("config.yaml"))
        .unwrap();
    let scanner = TreeScanner::new(fs);
    let dir = tree.display().to_string();
    let found = scanner.scan(&dir).unwrap();
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        ["content/bundles/v2/demo/bundle.yaml"],
        "only the real file"
    );
    let ids = scanner
        .content_ids(
            &dir,
            &["config.yaml", "content/bundles/v2/demo/bundle.yaml"],
        )
        .unwrap();
    assert_eq!(
        ids.keys().collect::<Vec<_>>(),
        ["content/bundles/v2/demo/bundle.yaml"],
        "a link is no file"
    );
}

/// A link above a library path (`content` pointing elsewhere) is a link in the path, so nothing
/// below it is read.
#[test]
fn a_scan_reads_nothing_through_a_link_above_a_library_path() {
    if !fixtures::runs_scripts() {
        return;
    }
    let root = fixtures::root();
    let fs = fixtures::fs();
    let tree = root.root().join(".ctxloom");
    let outside = root.root().join("outside");
    fixtures::mkdirs(outside.join("bundles/v2/evil"));
    fixtures::put_mode(outside.join("bundles/v2/evil/bundle.yaml"), "x\n", 0o644);
    fixtures::mkdirs(&tree);
    fs.symlink_dir(&outside, &tree.join("content")).unwrap();
    let scanner = TreeScanner::new(fs);
    let dir = tree.display().to_string();
    assert!(scanner.scan(&dir).unwrap().is_empty());
    assert!(scanner
        .content_ids(&dir, &["content/bundles/v2/evil/bundle.yaml"])
        .unwrap()
        .is_empty());
}

/// Files are read for the record only while their content id is still the one the scan found; a
/// changed file is left out and a missing path is absent.
#[test]
fn read_files_returns_the_bytes_whose_id_is_still_current() {
    let root = fixtures::root();
    let tree = root.root().join(".ctxloom");
    fixtures::mkdirs(&tree);
    fixtures::put_mode(tree.join("config.yaml"), "schema_version: 8\n", 0o644);
    fixtures::put_mode(tree.join("lock.yaml"), "changed since\n", 0o644);
    let scanner = TreeScanner::new(fixtures::fs());
    let current = library_tree::content_id(b"schema_version: 8\n");
    let read = scanner
        .read_files(
            &tree.display().to_string(),
            &[
                ("config.yaml", current.as_str()),
                ("lock.yaml", "an-older-id"),
                ("gone.yaml", "x"),
            ],
        )
        .unwrap();
    assert_eq!(
        read.into_iter().collect::<Vec<_>>(),
        [("config.yaml".to_string(), b"schema_version: 8\n".to_vec())]
    );
}

/// Only a path that is not there is nothing: a file where a directory should be fails the scan
/// instead of reading as an empty library.
#[test]
fn a_path_through_a_file_is_an_error_not_an_empty_library() {
    let root = fixtures::root();
    let tree = root.root().join(".ctxloom");
    fixtures::mkdirs(&tree);
    fixtures::put_mode(tree.join("content"), "a file, not a directory", 0o644);
    let scanner = TreeScanner::new(fixtures::fs());
    assert!(scanner.scan(&tree.display().to_string()).is_err());
    assert!(scanner.through_link(&tree, "content/bundles/v2").is_err());
    let mut found = std::collections::BTreeMap::new();
    assert!(scanner
        .walk(&tree.join("content/bundles"), "content/bundles", &mut found)
        .is_err());
    assert!(
        !scanner.through_link(&tree, "config.yaml").unwrap(),
        "a path that is not there is no link"
    );
}

/// The path-keyed reads fail rather than skip on a path through a file, and a file is read only by
/// its current content id.
#[test]
fn path_reads_through_a_file_fail_and_a_changed_file_is_not_read() {
    let root = fixtures::root();
    let tree = root.root().join(".ctxloom");
    fixtures::mkdirs(&tree);
    fixtures::put_mode(tree.join("content"), "a file", 0o644);
    fixtures::put_mode(tree.join("config.yaml"), "a: 1\n", 0o644);
    let scanner = TreeScanner::new(fixtures::fs());
    let dir = tree.display().to_string();
    assert!(scanner.content_ids(&dir, &["content/x"]).is_err());
    let id = library_tree::content_id(b"a: 1\n");
    assert!(scanner
        .read_files(&dir, &[("content/x", id.as_str())])
        .is_err());
    let read = scanner
        .read_files(&dir, &[("config.yaml", id.as_str())])
        .unwrap();
    assert_eq!(read["config.yaml"], b"a: 1\n");
    assert!(scanner
        .read_files(&dir, &[("config.yaml", "not-its-id")])
        .unwrap()
        .is_empty());
}
