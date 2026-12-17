//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::{state, v1};
use prost::Name;

/// Every tree-viewers message's type URL is in the `ctxloom.tree_viewers.v1`
/// package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_tree_viewers_package() {
    for url in [
        v1::OpenView::type_url(),
        v1::CloseView::type_url(),
        v1::Announce::type_url(),
        v1::ViewOpened::type_url(),
        v1::ViewClosed::type_url(),
        v1::Announced::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.tree_viewers.v1."), "{url}");
    }
}

/// The tree-viewers snapshot state is in a package of its own, versioned apart from its inputs.
#[test]
fn the_state_is_in_a_package_of_its_own() {
    let url = state::v1::TreeViewersState::type_url();
    assert!(url.starts_with("/ctxloom.tree_viewers.state.v1."), "{url}");
}
