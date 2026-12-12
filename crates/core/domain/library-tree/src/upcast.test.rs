//! A library stream recorded before the stream held ids only (D-ids-only)
//! holds `TreeObserved` events whose field 9 carries file bytes and sealed
//! secrets. Every reader of such a stream is handed the event as the current
//! build knows it: the ids, the bytes unread. The rule is the contract; the
//! wire alone would also skip a field it no longer names, but a stored shape
//! that changed is read through a registry.

use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Registry, Stream};

use super::{library_upcaster, recorded_with_bytes};
use crate::{LibraryAggregate, LibraryEvent, LIBRARY_DOMAIN};

const TREE: &str = "projects/p/checkouts/c/library";
const PATH: &str = "content/bundles/v2/demo/mcp/docs.yaml";
const SECRET: &str = "SECRET-HEADER-VALUE";

fn cover() -> Cover {
    Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    }
}

/// The registry of the domain as the daemon registers it.
fn registry() -> Registry {
    let mut registry = Registry::new();
    registry
        .aggregate_upcast::<LibraryAggregate>(LibraryAggregate::default, library_upcaster())
        .unwrap();
    registry
}

/// An observation recorded with the bytes replays as the ids it recorded.
#[test]
fn an_old_observation_that_carried_bytes_replays_as_the_ids_it_recorded() {
    let pages = [recorded_with_bytes(
        0,
        TREE,
        PATH,
        "id-1",
        SECRET.as_bytes(),
    )];
    let stream = Stream::<LibraryAggregate>::replay(cover(), &pages, &registry()).unwrap();
    let [envelope] = stream.events() else {
        panic!("one event: {:?}", stream.events().len())
    };
    let LibraryEvent::TreeObserved(observed) = envelope.event() else {
        panic!("a TreeObserved")
    };
    assert_eq!(observed.name, TREE);
    let changes: Vec<(&str, &str)> = observed
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.to_oid.as_str()))
        .collect();
    assert_eq!(changes, [(PATH, "id-1")]);
}

/// The stream folds to the same state as one recorded without the bytes: the
/// old field changes nothing the state holds.
#[test]
fn an_old_stream_folds_to_the_state_of_one_recorded_without_bytes() {
    let old = [recorded_with_bytes(
        0,
        TREE,
        PATH,
        "id-1",
        SECRET.as_bytes(),
    )];
    let plain = [recorded_with_bytes(0, TREE, PATH, "id-1", b"")];
    let from_old = Stream::<LibraryAggregate>::replay(cover(), &old, &registry()).unwrap();
    let from_plain = Stream::<LibraryAggregate>::replay(cover(), &plain, &registry()).unwrap();
    assert_eq!(from_old.state().state(), from_plain.state().state());
    assert_eq!(
        from_old.state().state().dirty.get(PATH).map(String::as_str),
        Some("id-1")
    );
}

/// What the build reads of the event holds no byte of the file: the secret
/// is nowhere in what a reader is given.
#[test]
fn the_secret_is_nowhere_in_what_a_reader_is_given() {
    let pages = [recorded_with_bytes(
        0,
        TREE,
        PATH,
        "id-1",
        SECRET.as_bytes(),
    )];
    let stream = Stream::<LibraryAggregate>::replay(cover(), &pages, &registry()).unwrap();
    assert!(
        !format!("{:?}", stream.events()).contains(SECRET),
        "the replayed event holds no bytes"
    );
}
