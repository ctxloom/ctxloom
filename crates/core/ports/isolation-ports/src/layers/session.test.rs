//! The session-home layer: a child's prepared home, rw, at its identity
//! target, and only that directory. A home that is not a plain directory is
//! refused, never mounted as something else.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::FakeTree;
use crate::{Access, LayerAt};

const HOME: &str = "/h/.ctxloom/projects/calm-otter/sessions/kid/home";

fn declared(tree: &FakeTree, dir: &str) -> Result<Vec<LayerMount>, LayerRefusal> {
    SessionHomeLayer::of(dir).mounts(&LayerAt { implicit: &[] }, tree)
}

/// A session's home directory is one writable mount at its own path.
#[test]
fn a_session_home_directory_is_one_rw_mount_at_its_identity_path() {
    let tree = FakeTree::new().dir(HOME);
    let got = declared(&tree, HOME).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].layer().as_str(), "session-home");
    assert_eq!(got[0].host(), HOME);
    assert_eq!(got[0].access(), Access::Rw);
    assert!(got[0].why().contains("session home"), "{}", got[0].why());
}

/// A session home that does not exist is refused as unavailable.
#[test]
fn a_session_home_that_is_absent_is_refused() {
    let tree = FakeTree::new().dir("/h/.ctxloom");
    let refused = declared(&tree, HOME).unwrap_err();
    assert_eq!(
        refused,
        LayerRefusal::SessionHomeUnavailable {
            path: HOME.to_string()
        }
    );
    assert_eq!(refused.code(), "isolation-ports-session-home-unavailable");
}

/// A session home that is a file instead of a directory is refused.
#[test]
fn a_session_home_that_is_a_file_is_refused() {
    let tree = FakeTree::new().file(HOME, "x");
    assert!(matches!(
        declared(&tree, HOME),
        Err(LayerRefusal::SessionHomeUnavailable { .. })
    ));
}
