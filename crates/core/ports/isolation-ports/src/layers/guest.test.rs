//! The guest-binary layer: the installed static ctxloom is one read-only file
//! mount at `/usr/local/bin/ctxloom`. A source that is not a plain file is
//! refused, never mounted as something else.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::FakeTree;
use crate::{Access, LayerAt};

const GUEST: &str = "/h/.local/lib/ctxloom/ctxloom-guest";

fn declared(tree: &FakeTree) -> Result<Vec<LayerMount>, LayerRefusal> {
    GuestBinaryLayer::of(GUEST).mounts(&LayerAt { implicit: &[] }, tree)
}

/// The guest binary is one read-only file mount at `/usr/local/bin/ctxloom`.
#[test]
fn the_guest_binary_is_one_read_only_mount_at_usr_local_bin_ctxloom() {
    let tree = FakeTree::new().file(GUEST, "elf");
    let got = declared(&tree).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].layer().as_str(), "guest-binary");
    assert_eq!(got[0].host(), GUEST);
    assert_eq!(got[0].target(), "/usr/local/bin/ctxloom");
    assert_eq!(got[0].access(), Access::Ro);
}

/// A guest binary that is missing or is a directory is refused as unavailable.
#[test]
fn a_guest_binary_that_is_absent_or_a_directory_is_refused_with_its_code() {
    let absent = FakeTree::new().dir("/h/.local/lib/ctxloom");
    let refused = declared(&absent).unwrap_err();
    assert_eq!(
        refused,
        LayerRefusal::GuestUnavailable {
            path: GUEST.to_string()
        }
    );
    assert_eq!(refused.code(), "isolation-ports-guest-unavailable");
    let dir = FakeTree::new().dir(GUEST);
    assert!(matches!(
        declared(&dir),
        Err(LayerRefusal::GuestUnavailable { .. })
    ));
}

/// A guest binary that is a symlink is refused, not followed.
#[test]
fn a_guest_binary_that_is_a_link_is_refused() {
    let link = FakeTree::new().link(GUEST);
    assert!(matches!(declared(&link), Err(LayerRefusal::Walk(_))));
}
