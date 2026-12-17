//! The listing's key: ids alone, chained on the last cause.

use sha2::{Digest, Sha256};

use super::*;

const TREE: &str = "projects/amber-quiet-heron/checkouts/brisk-copper-moth/library";

fn dirty(path: &str, oid: &str) -> DirtyPath {
    DirtyPath {
        path: path.to_string(),
        oid: oid.to_string(),
    }
}

/// A listing's key is the tree, the hashed last cause and the hashed file lines.
#[test]
fn the_key_is_the_tree_the_hashed_cause_and_the_hashed_file_lines() {
    let key = listing_key(TREE, "c-0", &[dirty("b", "2"), dirty("a", "1")]);
    let cause = hex::encode(Sha256::digest(b"c-0"));
    let lines = hex::encode(Sha256::digest(b"a\x001\nb\x002\n"));
    assert_eq!(key, format!("listed:{TREE}:{cause}:{lines}"));
}

/// The files are hashed in path order, so the key does not depend on the order a scanner
/// listed them.
#[test]
fn the_files_are_keyed_in_path_order_whatever_order_they_came_in() {
    assert_eq!(
        listing_key(TREE, "c", &[dirty("b", "2"), dirty("a", "1")]),
        listing_key(TREE, "c", &[dirty("a", "1"), dirty("b", "2")]),
    );
}

/// Changing the tree, cause or any file's path or id changes the key, so distinct listings
/// never collide.
#[test]
fn each_part_of_what_was_seen_changes_the_key() {
    let base = listing_key(TREE, "c", &[dirty("a", "1")]);
    for other in [
        listing_key("users/me/library", "c", &[dirty("a", "1")]),
        listing_key(TREE, "c2", &[dirty("a", "1")]),
        listing_key(TREE, "c", &[dirty("a", "2")]),
        listing_key(TREE, "c", &[dirty("b", "1")]),
        listing_key(TREE, "c", &[]),
    ] {
        assert_ne!(base, other);
    }
}

/// A path and its content id cannot be run together to forge another pair's key.
#[test]
fn a_path_and_its_oid_cannot_be_confused_across_the_separator() {
    assert_ne!(
        listing_key(TREE, "c", &[dirty("a", "b1")]),
        listing_key(TREE, "c", &[dirty("ab", "1")]),
    );
}

/// Because each key chains on the last cause, a tree that flips between two listings
/// never repeats a key and so is never wrongly deduplicated.
#[test]
fn a_to_b_to_a_to_b_never_repeats_a_key_because_each_chains_on_the_last() {
    // Each key becomes the next listing's last cause, as the record folds it: the listings
    // repeat, the keys never do.
    let a: Vec<DirtyPath> = Vec::new();
    let b = vec![dirty("content/bundles/v2/demo/bundle.yaml", "b0b")];
    let mut cause = "baseline".to_string();
    let mut keys = Vec::new();
    for seen in [&b, &a, &b, &a, &b] {
        let key = listing_key(TREE, &cause, seen);
        keys.push(key.clone());
        cause = key;
    }
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "{keys:?}");
}

/// A listing is sent as a fact on the tree's stream, keyed by what it saw and carrying its
/// wire payload.
#[test]
fn a_listings_book_is_a_fact_on_the_trees_stream_keyed_by_what_it_saw() {
    use angzarr_embedded::markup::DomainMessage as _;
    use angzarr_embedded::v1::fact_page::Provenance;
    let project = sessions::ProjectName::parse("projects/amber-quiet-heron").unwrap();
    let tree = TreeName::checkout(project, "brisk-copper-moth").unwrap();
    let fact = crate::RecordTreeListed {
        name: tree.to_string(),
        base_cause: "c-0".to_string(),
        files: vec![dirty("a", "1")],
    };
    let book = listing_book(&tree, &fact);
    let cover = book.cover.unwrap();
    assert_eq!(cover.aggregate, crate::LIBRARY_DOMAIN);
    assert_eq!(cover.root, Some(tree.root()));
    let sent = book.page.unwrap();
    let Some(Provenance::External(origin)) = sent.provenance else {
        panic!("a fact")
    };
    assert_eq!(
        origin.external_id,
        listing_key(TREE, "c-0", &[dirty("a", "1")])
    );
    assert!(!origin.description.is_empty());
    let payload = sent.payload.unwrap();
    let back = <library_domain_proto::v1::RecordTreeListed as prost::Message>::decode(
        payload.value.as_ref(),
    )
    .unwrap();
    assert_eq!(back, fact.to_wire());
}

/// A file's content id is the hex SHA-256 of its bytes.
#[test]
fn a_content_id_is_the_sha256_of_its_bytes() {
    assert_eq!(
        crate::content_id(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_ne!(crate::content_id(b"abc"), crate::content_id(b"abd"));
}
