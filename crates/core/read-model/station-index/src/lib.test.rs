//! The station index: a site's attachment folded from its stream, answered as
//! the evidence a command that needs a station carries.

use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Payload, ProjectorHandler, Timestamp};
use station::{
    station_root, StationAttached, StationCredentialRevoked, StationEvent, StationKind,
    StationReleased, StationRetired, STATION_DOMAIN,
};

use crate::{caught_up, StationIndex, StationIndexes};

fn attached(site: &str, kind: StationKind, parent: &str) -> StationEvent {
    StationEvent::StationAttached(StationAttached {
        site: site.to_string(),
        kind,
        parent: parent.to_string(),
    })
}

fn host(site: &str) -> StationEvent {
    attached(site, StationKind::Host, "")
}

fn revoked(site: &str) -> StationEvent {
    StationEvent::StationCredentialRevoked(StationCredentialRevoked {
        site: site.to_string(),
    })
}

fn released(site: &str) -> StationEvent {
    StationEvent::StationReleased(StationReleased {
        site: site.to_string(),
    })
}

/// The station stream of `site`: `events` from `first` on, each recorded at
/// its sequence's second.
fn on(site: &str, domain: &str, first: u64, events: Vec<StationEvent>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, event)| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(event_page::Body::Event(event.to_any())),
            meta: Some(EventMeta {
                recorded_at: Some(Timestamp {
                    seconds: 1000 + sequence as i64,
                    nanos: 0,
                }),
                ..EventMeta::default()
            }),
        })
        .collect();
    let next = pages
        .last()
        .map_or(0, |p| p.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: Some(station_root(site)),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
        ..Default::default()
    }
}

/// Whether the index holds a station on `site`.
fn live(index: &StationIndex, site: &str) -> bool {
    index.site(site).is_some_and(|row| row.live)
}

/// A site's attach makes it live, with the kind and parent it carried and when it was attached.
#[test]
fn an_attach_makes_the_site_live_with_its_kind_and_parent() {
    let mut index = StationIndex::new();
    index
        .project(&on(
            "c-1",
            STATION_DOMAIN,
            0,
            vec![attached("c-1", StationKind::Container, "host-1")],
        ))
        .unwrap();
    let row = index.site("c-1").expect("a row");
    assert_eq!(
        (row.live, row.kind, row.parent.as_str()),
        (true, Some(StationKind::Container), "host-1")
    );
    assert_eq!(
        row.attached_at,
        Some(Timestamp {
            seconds: 1000,
            nanos: 0
        })
    );
}

/// A release and a revoked credential each end the attachment.
#[test]
fn a_release_or_a_revocation_ends_the_attachment() {
    for ending in [vec![released("h"), revoked("h")], vec![revoked("h")]] {
        let mut index = StationIndex::new();
        let mut events = vec![host("h")];
        events.extend(ending);
        index.project(&on("h", STATION_DOMAIN, 0, events)).unwrap();
        assert!(!live(&index, "h"));
    }
}

/// A new attach over a recorded one (its holder died without a release) leaves the site live.
#[test]
fn an_attach_over_a_recorded_one_leaves_the_site_live() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", STATION_DOMAIN, 0, vec![host("h"), host("h")]))
        .unwrap();
    assert!(live(&index, "h"));
}

/// A retired site is not live and says it is retired.
#[test]
fn a_retired_site_is_not_live() {
    let mut index = StationIndex::new();
    index
        .project(&on(
            "c-1",
            STATION_DOMAIN,
            0,
            vec![
                host("c-1"),
                revoked("c-1"),
                StationEvent::StationRetired(StationRetired {
                    site: "c-1".to_string(),
                }),
            ],
        ))
        .unwrap();
    let row = index.site("c-1").unwrap();
    assert!(row.retired && !row.live);
}

/// A site nothing attached to is no row.
#[test]
fn a_site_nothing_attached_to_has_no_row() {
    assert_eq!(StationIndex::new().site("h"), None);
}

/// Events folded in two books of one stream fold as one: the second book continues the first.
#[test]
fn a_streams_later_book_continues_its_earlier_one() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", STATION_DOMAIN, 0, vec![host("h")]))
        .unwrap();
    index
        .project(&on(
            "h",
            STATION_DOMAIN,
            1,
            vec![released("h"), revoked("h")],
        ))
        .unwrap();
    assert!(!live(&index, "h"));
}

/// A tombstone closes the stream, so the site holds no attachment afterwards.
#[test]
fn a_tombstone_closes_the_stream() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", STATION_DOMAIN, 0, vec![host("h")]))
        .unwrap();
    let mut again = on("h", STATION_DOMAIN, 1, vec![]);
    again
        .pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    again.next_sequence = Some(angzarr_embedded::v1::Sequence::at(2));
    index.project(&again).unwrap();
    assert_eq!(index.site("h"), None);
}

/// A book from a domain other than station is ignored.
#[test]
fn another_domains_book_is_none_of_its() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", "sessions", 0, vec![host("h")]))
        .unwrap();
    assert_eq!(index.site("h"), None);
}

/// The index folds on the projector port under its name, and gives no view of a stream: it
/// answers by site id, from memory.
#[test]
fn the_projector_folds_under_its_name_and_gives_no_view() {
    use held_projection::Model as _;
    let model = StationIndexes::default();
    let response = ready(model.dispatch(&ProjectRequest {
        events: Some(on("h", STATION_DOMAIN, 0, vec![host("h")])),
    }))
    .unwrap();
    assert!(response.projection.is_none());
    assert_eq!(model.name(), "station-index");
    assert!(live(&model.index(), "h"));
    let cover = Cover {
        aggregate: STATION_DOMAIN.to_string(),
        root: Some(station_root("h")),
        edition: None,
    };
    assert!(StationIndex::new().view(&cover).is_none());
    let _ = caught_up(model);
}
