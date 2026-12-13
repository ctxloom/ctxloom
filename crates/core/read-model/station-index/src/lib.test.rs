//! The station index: a site's attachment folded from its stream, answered as
//! the evidence a command that needs a station carries.

use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Payload, ProjectorHandler, Timestamp};
use station::{
    station_root, StationAttached, StationCredentialRevoked, StationEvent, StationKind,
    StationLapsed, StationReleased, StationRetired, StationTakenOver, STATION_DOMAIN,
};

use crate::{caught_up, StationEvidence, StationIndex, StationIndexes};

fn attached(site: &str, epoch: u32, kind: StationKind, parent: &str) -> StationEvent {
    StationEvent::StationAttached(StationAttached {
        site: site.to_string(),
        epoch,
        ttl_seconds: 30,
        kind,
        parent: parent.to_string(),
        request: String::new(),
    })
}

fn host(site: &str, epoch: u32) -> StationEvent {
    attached(site, epoch, StationKind::Host, "")
}

fn lapsed(site: &str, epoch: u32) -> StationEvent {
    StationEvent::StationLapsed(StationLapsed {
        site: site.to_string(),
        epoch,
    })
}

fn revoked(site: &str, epoch: u32) -> StationEvent {
    StationEvent::StationCredentialRevoked(StationCredentialRevoked {
        site: site.to_string(),
        epoch,
    })
}

/// The station stream of `site`: `events` from `first` on, each recorded at
/// its sequence's second.
fn on(site: &str, domain: &str, first: u64, events: Vec<StationEvent>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, event)| EventPage {
            sequence,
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
    let next = pages.last().map_or(0, |p| p.sequence + 1);
    EventBook {
        cover: Some(Cover {
            domain: domain.to_string(),
            root: Some(station_root(site)),
            edition: None,
        }),
        pages,
        next_sequence: next,
        snapshot: None,
        ..Default::default()
    }
}

fn evidence(site: &str, epoch: u32, live: bool) -> StationEvidence {
    StationEvidence {
        site: site.to_string(),
        epoch,
        live,
    }
}

/// A site's attach makes it live at its epoch, with the kind and parent it
/// carried and when it was attached.
#[test]
fn an_attach_makes_the_site_live_at_its_epoch_with_its_kind_and_parent() {
    let mut index = StationIndex::new();
    index
        .project(&on(
            "c-1",
            STATION_DOMAIN,
            0,
            vec![attached("c-1", 1, StationKind::Container, "host-1")],
        ))
        .unwrap();
    let row = index.site("c-1").expect("a row");
    assert_eq!(
        (row.epoch, row.live, row.kind, row.parent.as_str()),
        (1, true, Some(StationKind::Container), "host-1")
    );
    assert_eq!(
        row.attached_at,
        Some(Timestamp {
            seconds: 1000,
            nanos: 0
        })
    );
    assert_eq!(index.evidence("c-1"), evidence("c-1", 1, true));
}

/// A lapse, a release and a revoked credential each end the attachment but keep the epoch, so a
/// reader names the epoch that went away.
#[test]
fn a_lapse_a_release_or_a_revocation_ends_the_attachment_and_keeps_its_epoch() {
    for ending in [
        vec![lapsed("h", 1), revoked("h", 1)],
        vec![
            StationEvent::StationReleased(StationReleased {
                site: "h".to_string(),
                epoch: 1,
            }),
            revoked("h", 1),
        ],
        vec![revoked("h", 1)],
    ] {
        let mut index = StationIndex::new();
        let mut events = vec![host("h", 1)];
        events.extend(ending);
        index.project(&on("h", STATION_DOMAIN, 0, events)).unwrap();
        assert_eq!(index.evidence("h"), evidence("h", 1, false));
    }
}

/// A takeover raises the epoch in one decision, and the new attachment is live.
#[test]
fn a_takeover_leaves_the_site_live_at_the_next_epoch() {
    let mut index = StationIndex::new();
    index
        .project(&on(
            "h",
            STATION_DOMAIN,
            0,
            vec![
                host("h", 1),
                StationEvent::StationTakenOver(StationTakenOver {
                    site: "h".to_string(),
                    epoch: 1,
                }),
                revoked("h", 1),
                host("h", 2),
            ],
        ))
        .unwrap();
    assert_eq!(index.evidence("h"), evidence("h", 2, true));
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
                host("c-1", 1),
                revoked("c-1", 1),
                StationEvent::StationRetired(StationRetired {
                    site: "c-1".to_string(),
                }),
            ],
        ))
        .unwrap();
    let row = index.site("c-1").unwrap();
    assert!(row.retired && !row.live);
}

/// A site nothing attached to is no row, and its evidence is epoch 0, not live: what an attach
/// is decided against.
#[test]
fn a_site_nothing_attached_to_has_epoch_zero_and_is_not_live() {
    let index = StationIndex::new();
    assert_eq!(index.site("h"), None);
    assert_eq!(index.evidence("h"), evidence("h", 0, false));
}

/// The sites live now are listed by id, whatever order their streams were folded in.
#[test]
fn the_live_sites_are_listed_by_id_whatever_order_they_came_in() {
    let mut index = StationIndex::new();
    for site in ["c", "a", "b"] {
        index
            .project(&on(site, STATION_DOMAIN, 0, vec![host(site, 1)]))
            .unwrap();
    }
    index
        .project(&on("b", STATION_DOMAIN, 1, vec![lapsed("b", 1)]))
        .unwrap();
    let sites: Vec<String> = index.live_sites().into_iter().map(|row| row.site).collect();
    assert_eq!(sites, ["a", "c"]);
}

/// Events folded in two books of one stream fold as one: the second book continues the first.
#[test]
fn a_streams_later_book_continues_its_earlier_one() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", STATION_DOMAIN, 0, vec![host("h", 1)]))
        .unwrap();
    index
        .project(&on(
            "h",
            STATION_DOMAIN,
            1,
            vec![lapsed("h", 1), revoked("h", 1)],
        ))
        .unwrap();
    assert_eq!(index.evidence("h"), evidence("h", 1, false));
}

/// A tombstone closes the stream, so the site holds no attachment afterwards.
#[test]
fn a_tombstone_closes_the_stream() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", STATION_DOMAIN, 0, vec![host("h", 1)]))
        .unwrap();
    let mut again = on("h", STATION_DOMAIN, 1, vec![]);
    again
        .pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    again.next_sequence = 2;
    index.project(&again).unwrap();
    assert_eq!(index.site("h"), None);
}

/// A book from a domain other than station is ignored.
#[test]
fn another_domains_book_is_none_of_its() {
    let mut index = StationIndex::new();
    index
        .project(&on("h", "sessions", 0, vec![host("h", 1)]))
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
        events: Some(on("h", STATION_DOMAIN, 0, vec![host("h", 1)])),
    }))
    .unwrap();
    assert!(response.projection.is_none());
    assert_eq!(model.name(), "station-index");
    assert_eq!(model.index().evidence("h"), evidence("h", 1, true));
    let cover = Cover {
        domain: STATION_DOMAIN.to_string(),
        root: Some(station_root("h")),
        edition: None,
    };
    assert!(StationIndex::new().view(&cover).is_none());
    let _ = caught_up(model);
}

/// The row names the request that made the last attach, so a request seen again is told from a
/// new one by reading the site: empty for a station's own attach.
#[test]
fn test_the_row_names_the_request_of_the_last_attach() {
    let mut index = StationIndex::new();
    let with = |request: &str| {
        StationEvent::StationAttached(StationAttached {
            site: "s".to_string(),
            epoch: 1,
            ttl_seconds: 30,
            kind: StationKind::Host,
            parent: String::new(),
            request: request.to_string(),
        })
    };
    index
        .project(&on("s", STATION_DOMAIN, 0, vec![with("req-1")]))
        .unwrap();
    assert_eq!(index.site("s").unwrap().attach_request, "req-1");
    index
        .project(&on("s", STATION_DOMAIN, 1, vec![lapsed("s", 1), with("")]))
        .unwrap();
    assert_eq!(index.site("s").unwrap().attach_request, "");
}
