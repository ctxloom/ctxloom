//! A library stream recorded before the stream held ids only (D-ids-only)
//! holds `TreeObserved` events whose field 9 carries file bytes and sealed
//! secrets. Every reader of such a stream is handed the event as the current
//! build knows it: the ids, with the bytes neither decoded nor in the
//! payload. The decoded tests below hold for the wire alone (prost skips a
//! field it no longer names); the PAYLOAD tests at the end are the rule's
//! own, since an outbox, a stream or a dump reads bytes, not events.

use angzarr_embedded::testing::block_on_ready;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Registry, Stream};

use super::{library_upcaster, recorded_with_bytes};
use crate::{LibraryAggregate, LibraryEvent, LIBRARY_DOMAIN};

const TREE: &str = "projects/p/checkouts/c/library";
const PATH: &str = "content/bundles/v2/demo/mcp/docs.yaml";
const SECRET: &str = "SECRET-HEADER-VALUE";

/// The library aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::Library<LibraryAggregate>;

fn cover() -> Cover {
    Cover {
        aggregate: LIBRARY_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    }
}

/// The registry of the domain as the daemon registers it.
fn registry() -> Registry {
    let mut registry = Registry::new();
    crate::register_library(&mut registry, LibraryAggregate::default).unwrap();
    registry
        .upcast_with(LIBRARY_DOMAIN, library_upcaster())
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
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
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
    let from_old = block_on_ready(Stream::<Adapter>::replay(cover(), &old, &registry())).unwrap();
    let from_plain =
        block_on_ready(Stream::<Adapter>::replay(cover(), &plain, &registry())).unwrap();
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
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert!(
        !format!("{:?}", stream.events()).contains(SECRET),
        "the replayed event holds no bytes"
    );
}

// What is HANDED ON is the payload, not only what the aggregate decodes: an
// outbox, a gRPC stream, a store dump and a remote runner read the bytes. The
// removed field must be gone from them, and an event this build wrote must
// pass through untouched.

/// The `Any` the page carries.
fn payload_of(page: &angzarr_embedded::v1::EventPage) -> angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(any)) => any.clone(),
        other => panic!("an event page: {other:?}"),
    }
}

fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// The upcast payload holds neither the file's text nor the sealed blob that
/// version 0 recorded beside it.
#[test]
fn the_upcast_payload_holds_no_byte_of_the_file_or_its_sealed_secret() {
    let stored = payload_of(&recorded_with_bytes(
        0,
        TREE,
        PATH,
        "id-1",
        SECRET.as_bytes(),
    ));
    assert!(
        holds(&stored.value, SECRET.as_bytes()),
        "the fixture carries the secret"
    );
    let upcast = library_upcaster().upcast_event(&stored).unwrap();
    assert!(
        !holds(&upcast.value, SECRET.as_bytes()),
        "the file's text is in the upcast payload"
    );
    assert!(
        !holds(&upcast.value, b"sealed"),
        "the sealed blob is in the upcast payload"
    );
    // The rule answers the current type, not the frozen one it took.
    assert_eq!(
        upcast.type_url,
        <library_domain_proto::v1::TreeObserved as prost::Name>::type_url()
    );
}

/// What the upcast payload names is what version 0 named, less the bytes.
#[test]
fn the_upcast_payload_is_the_event_less_its_bytes() {
    use prost::Message;
    let with = payload_of(&recorded_with_bytes(
        0,
        TREE,
        PATH,
        "id-1",
        SECRET.as_bytes(),
    ));
    let without = payload_of(&recorded_with_bytes(0, TREE, PATH, "id-1", b""));
    let upcast = library_upcaster().upcast_event(&with).unwrap();
    assert_eq!(upcast.value, without.value);
    let decoded = library_domain_proto::v1::TreeObserved::decode(&upcast.value[..]).unwrap();
    assert_eq!(decoded.changes[0].to_oid, "id-1");
}

/// An event with no bytes in it, as this build writes it, is handed on byte for byte.
#[test]
fn an_event_this_build_wrote_is_handed_on_unchanged() {
    let mut stored = payload_of(&recorded_with_bytes(0, TREE, PATH, "id-1", b""));
    // As this build writes it: under the current type's name, which no rule takes.
    stored.type_url = <library_domain_proto::v1::TreeObserved as prost::Name>::type_url();
    let upcast = library_upcaster().upcast_event(&stored).unwrap();
    assert_eq!(upcast, stored);
}

/// The domain's registry as the daemon builds it passes angzarr's check: no rule takes a type
/// the aggregate holds as current, no two rules take one type, and every chain ends in
/// current types.
#[test]
fn the_upcaster_passes_the_registry_check() {
    let checked = registry().check();
    assert!(checked.is_ok(), "{:?}", checked.err());
}

/// Registering a rule that takes a current type, the old same-type recast, is refused, naming the
/// component and the type (decision 14.155: angzarr refuses an upcaster's problems when it is
/// registered, where `Registry::check` found them before).
#[test]
fn registering_a_rule_taking_a_current_type_is_refused_naming_it() {
    use angzarr_embedded::Misconfigured;
    let mut registry = Registry::new();
    crate::register_library(&mut registry, LibraryAggregate::default).unwrap();
    let same_type = "ctxloom.library.v1.TreeObserved";
    let refused = registry
        .upcast_with(
            LIBRARY_DOMAIN,
            angzarr_embedded::Upcaster::new("library-upcaster", LIBRARY_DOMAIN).on_event(
                same_type,
                &[same_type],
                |stored| Ok(stored.clone()),
            ),
        )
        .map(drop)
        .expect_err("a current type is taken");
    assert_eq!(
        refused,
        Misconfigured::UpcastFromCurrentType {
            component: "library".to_string(),
            from_type: same_type.to_string(),
        }
    );
}
