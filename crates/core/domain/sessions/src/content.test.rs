//! What a library change owes a session, judged by content id against the
//! loadout the run recorded.

use crate::aggregate::tests::Session;
use crate::{ContentOwed, LoadedFile, Loadout, RecordContentChanged, SessionEvent};

const BUNDLE_FILE: &str = "content/bundles/v2/demo/fragments/example.md";
const TREE: &str = "projects/p/checkouts/c/library";

fn file(tree: &str, path: &str, id: &str) -> LoadedFile {
    LoadedFile {
        tree: tree.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    }
}

fn loaded(files: Vec<LoadedFile>) -> Loadout {
    Loadout {
        trees: vec![TREE.to_string()],
        bundles: vec!["demo".to_string()],
        files,
        agent: String::new(),
        profiles: Vec::new(),
    }
}

fn change(loaded: Option<Loadout>, changed: Vec<LoadedFile>) -> RecordContentChanged {
    RecordContentChanged {
        tree: TREE.to_string(),
        changed,
        loaded,
    }
}

/// A drawn-on file whose id is not the id the loadout holds is owed, naming
/// its bundle and path.
#[test]
fn test_changed_id_of_a_loaded_file_is_owed() {
    let fact = change(
        Some(loaded(vec![file(TREE, BUNDLE_FILE, "old")])),
        vec![file(TREE, BUNDLE_FILE, "new")],
    );
    let owed = super::owed_by_content(&fact).expect("owed");
    assert_eq!(owed.bundles, ["demo"]);
    assert_eq!(owed.changed, vec![file(TREE, BUNDLE_FILE, "new")]);
}

/// The id the context already holds is no news: a change back to it, or a
/// re-listing of it, owes nothing.
#[test]
fn test_same_id_as_the_loadout_is_not_owed() {
    let fact = change(
        Some(loaded(vec![file(TREE, BUNDLE_FILE, "same")])),
        vec![file(TREE, BUNDLE_FILE, "same")],
    );
    assert_eq!(super::owed_by_content(&fact), None);
}

/// A new file in a bundle the loadout names (no id held) and a removed file
/// the loadout holds (empty id now) are owed; a removed file it never held
/// is not.
#[test]
fn test_added_and_removed_files_are_owed_only_when_the_loadout_differs() {
    let added = change(
        Some(loaded(Vec::new())),
        vec![file(TREE, BUNDLE_FILE, "id")],
    );
    assert!(super::owed_by_content(&added).is_some());
    let removed = change(
        Some(loaded(vec![file(TREE, BUNDLE_FILE, "id")])),
        vec![file(TREE, BUNDLE_FILE, "")],
    );
    assert!(super::owed_by_content(&removed).is_some());
    let never_held = change(Some(loaded(Vec::new())), vec![file(TREE, BUNDLE_FILE, "")]);
    assert_eq!(super::owed_by_content(&never_held), None);
}

/// A file no bundle of the loadout names, and a change of a tree the loadout
/// does not draw on, owe nothing; the tree's config is drawn on by every
/// loadout.
#[test]
fn test_only_drawn_on_paths_of_drawn_on_trees_are_owed() {
    let held = Some(loaded(Vec::new()));
    let other_bundle = change(
        held.clone(),
        vec![file(TREE, "content/bundles/v2/other/a.md", "x")],
    );
    assert_eq!(super::owed_by_content(&other_bundle), None);
    let mut other_tree = change(
        held.clone(),
        vec![file("users/me/library", BUNDLE_FILE, "x")],
    );
    other_tree.tree = "users/me/library".to_string();
    assert_eq!(super::owed_by_content(&other_tree), None);
    let config = change(held, vec![file(TREE, "config.yaml", "x")]);
    assert_eq!(
        super::owed_by_content(&config).expect("owed").bundles,
        ["config"]
    );
}

/// With no loadout on the evidence there is nothing the context was given to
/// compare, so nothing is owed.
#[test]
fn test_no_loadout_evidence_owes_nothing() {
    let fact = change(None, vec![file(TREE, BUNDLE_FILE, "new")]);
    assert_eq!(super::owed_by_content(&fact), None);
}

/// The key of a change is a function of the ids alone, whatever order they
/// are listed in, and a different id is a different key; a redelivery's key
/// likewise.
#[test]
fn test_keys_are_a_function_of_the_content_ids() {
    let a = file(TREE, "a", "1");
    let b = file(TREE, "b", "2");
    assert_eq!(
        crate::owed_content_key("s", TREE, &[a.clone(), b.clone()]),
        crate::owed_content_key("s", TREE, &[b.clone(), a.clone()])
    );
    assert_ne!(
        crate::owed_content_key("s", TREE, std::slice::from_ref(&a)),
        crate::owed_content_key("s", TREE, &[file(TREE, "a", "9")])
    );
    assert_eq!(
        crate::content_redelivery_key("s", 0, &[a.clone(), b.clone()]),
        crate::content_redelivery_key("s", 0, &[b.clone(), a.clone()])
    );
    assert_ne!(
        crate::content_redelivery_key("s", 0, &[a.clone()]),
        crate::content_redelivery_key("s", 1, &[a]),
        "the same files after another delivery are a delivery of their own"
    );
}

/// A live session records the owed change as `ContentOwed`, once under its
/// key; a stream with no session records nothing.
#[test]
fn test_session_records_what_the_content_ids_owe() {
    let mut session = Session::minted();
    let fact = change(
        Some(loaded(vec![file(TREE, BUNDLE_FILE, "old")])),
        vec![file(TREE, BUNDLE_FILE, "new")],
    );
    let events = session.fact(fact.clone(), "owed-ids:s:1");
    let [SessionEvent::ContentOwed(owed)] = events.as_slice() else {
        panic!("one ContentOwed: {events:?}");
    };
    assert_eq!(owed.tree, TREE);
    assert_eq!(owed.bundles, ["demo"]);
    let same = ContentOwed {
        tree: owed.tree.clone(),
        ..owed.clone()
    };
    assert_eq!(&same, owed);

    let mut none = Session::new();
    assert!(none.fact(fact, "owed-ids:s:1").is_empty());
}
