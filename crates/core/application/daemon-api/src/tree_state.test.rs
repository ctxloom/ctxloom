//! What the record holds of a tree, as `GetTreeState` says it: ids by path,
//! in path order, and the commit seen; nothing for a tree never observed.

use daemon_proto::v1;
use library_tree::Library;

use super::tree_state_of;

fn library() -> Library {
    let mut library = Library {
        name: "users/me/library".to_string(),
        head: "abc123".to_string(),
        ..Library::default()
    };
    library
        .dirty
        .insert("b/two.md".to_string(), "oid-2".to_string());
    library
        .dirty
        .insert("a/one.md".to_string(), "oid-1".to_string());
    // A path a step took away carries no id and is not listed.
    library.dirty.insert("gone.md".to_string(), String::new());
    library
}

/// The tree's files at their content ids, in path order, with the commit last seen, and the tree named as asked.
#[test]
fn test_a_tree_state_is_its_listing_in_path_order_and_its_head() {
    let state = tree_state_of("users/me/library", Some(&library()));
    assert_eq!(
        state,
        v1::TreeState {
            tree: "users/me/library".to_string(),
            head: "abc123".to_string(),
            entries: vec![
                v1::TreeEntry {
                    path: "a/one.md".to_string(),
                    content_id: "oid-1".to_string(),
                },
                v1::TreeEntry {
                    path: "b/two.md".to_string(),
                    content_id: "oid-2".to_string(),
                },
            ],
        }
    );
}

/// A tree the record never saw is empty, not an error: a station reconciles from nothing.
#[test]
fn test_a_tree_never_observed_is_empty() {
    assert_eq!(
        tree_state_of("users/me/library", None),
        v1::TreeState {
            tree: "users/me/library".to_string(),
            head: String::new(),
            entries: Vec::new(),
        }
    );
}

mod answers {
    use std::sync::Arc;

    use daemon_proto::v1;

    use crate::server::tests::{fixture, observing, Gits};
    use crate::ApiError;

    /// A daemon that observes no library says it serves no tree state (unimplemented), not that something broke; one that does, asked for no tree, says the request is invalid.
    #[tokio::test]
    async fn a_tree_state_that_cannot_be_asked_is_unimplemented_or_invalid() {
        let f = fixture(vec!["calm-quiet-heron"]);
        let none = f
            .api
            .get_tree_state(v1::GetTreeStateRequest {
                tree: "users/me/library".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(none, ApiError::Unimplemented { .. }), "{none:?}");
        let gits = Arc::new(Gits::default());
        let api = f.restarted().await.observing(observing(&f.world, &gits));
        let empty = api
            .get_tree_state(v1::GetTreeStateRequest::default())
            .await
            .unwrap_err();
        assert!(matches!(empty, ApiError::Refused(_)), "{empty:?}");
        let named = api
            .get_tree_state(v1::GetTreeStateRequest {
                tree: "users/me/library".to_string(),
            })
            .await
            .unwrap();
        assert_eq!(named.tree, "users/me/library");
        assert!(named.entries.is_empty(), "a tree never observed is empty");
    }
}
