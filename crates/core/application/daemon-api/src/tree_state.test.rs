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
