//! The link-safe walk: a path is reached one component at a time, by lstat,
//! and a link anywhere on it is refused.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use coded_diagnostic::Diagnostic;

use super::*;

/// A tree of fixed kinds; every path not listed is absent.
struct Fake(BTreeMap<PathBuf, TreeKind>);

fn fake(entries: &[(&str, TreeKind)]) -> Fake {
    Fake(
        entries
            .iter()
            .map(|(p, k)| (PathBuf::from(p), *k))
            .collect(),
    )
}

impl HostTree for Fake {
    fn kind(&self, path: &Path) -> Result<Option<TreeKind>, TreeError> {
        Ok(self.0.get(path).copied())
    }
    fn entries(&self, _dir: &Path) -> Result<Vec<(OsString, TreeKind)>, TreeError> {
        unimplemented!()
    }
    fn read_small_file(&self, _file: &Path) -> Result<Vec<u8>, TreeError> {
        unimplemented!()
    }
    fn ensure_dir(&self, _parent: &Path, _name: &OsStr) -> Result<(), TreeError> {
        unimplemented!()
    }
    fn ensure_marker(&self, _parent: &Path, _id: &str) -> Result<(), TreeError> {
        unimplemented!()
    }
}

/// Walking a path of real directories finds the entry with its kind.
#[test]
fn a_path_of_real_directories_is_found_with_its_kind() {
    let t = fake(&[
        ("/p/.ctxloom", TreeKind::Dir),
        ("/p/.ctxloom/cache", TreeKind::Dir),
    ]);
    assert_eq!(
        walk(&t, Path::new("/p"), Path::new(".ctxloom/cache")),
        Ok(Walked::Found(
            PathBuf::from("/p/.ctxloom/cache"),
            TreeKind::Dir
        ))
    );
}

/// A missing entry is reported absent at the first component that does not
/// exist.
#[test]
fn an_absent_entry_is_reported_absent_at_the_first_missing_component() {
    let t = fake(&[("/p/.ctxloom", TreeKind::Dir)]);
    assert_eq!(
        walk(&t, Path::new("/p"), Path::new(".ctxloom/project-id")),
        Ok(Walked::Absent(PathBuf::from("/p/.ctxloom/project-id")))
    );
    assert_eq!(
        walk(&t, Path::new("/p"), Path::new("nope/deeper")),
        Ok(Walked::Absent(PathBuf::from("/p/nope")))
    );
}

/// A symlink in the middle of the path is refused, naming the link and its
/// component.
#[test]
fn a_link_in_the_middle_is_refused_naming_the_link() {
    let t = fake(&[("/p/.ctxloom", TreeKind::Link)]);
    let err = walk(&t, Path::new("/p"), Path::new(".ctxloom/cache")).unwrap_err();
    assert_eq!(
        err,
        WalkRefusal::ProtectedPathSymlink {
            path: "/p/.ctxloom".into(),
            component: ".ctxloom".into()
        }
    );
    assert_eq!(err.code(), "isolation-ports-protected-path-symlink");
}

/// A symlink as the final component is refused as well.
#[test]
fn a_link_at_the_end_is_refused_too() {
    let t = fake(&[("/p/.git", TreeKind::Link)]);
    assert!(matches!(
        walk(&t, Path::new("/p"), Path::new(".git")),
        Err(WalkRefusal::ProtectedPathSymlink { .. })
    ));
}

/// A file where a directory is needed on the way is refused as a protected
/// path.
#[test]
fn a_file_where_a_directory_is_needed_is_refused() {
    let t = fake(&[("/p/.ctxloom", TreeKind::File)]);
    assert!(matches!(
        walk(&t, Path::new("/p"), Path::new(".ctxloom/cache")),
        Err(WalkRefusal::ProtectedPathSymlink { .. })
    ));
}

/// A file as the last component is found as a file, not refused.
#[test]
fn a_file_at_the_end_is_found_as_a_file() {
    let t = fake(&[("/p/.git", TreeKind::File)]);
    assert_eq!(
        walk(&t, Path::new("/p"), Path::new(".git")),
        Ok(Walked::Found(PathBuf::from("/p/.git"), TreeKind::File))
    );
}

/// A relative part with `..` or a leading slash is refused before the tree is
/// touched.
#[test]
fn a_parent_reference_or_absolute_rel_is_refused_before_any_lstat() {
    let t = fake(&[]);
    for bad in ["../x", "/abs", "a/../b"] {
        assert!(
            matches!(
                walk(&t, Path::new("/p"), Path::new(bad)),
                Err(WalkRefusal::ProtectedPathSymlink { .. })
            ),
            "{bad}"
        );
    }
}
