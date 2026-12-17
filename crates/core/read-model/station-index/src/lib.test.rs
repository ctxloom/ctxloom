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
        resequenced: false,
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

// ------------------------------------------------------ the index kept in its projection

mod kept {
    use std::sync::Arc;

    use projection_ports::MemoryProjection;

    use super::*;
    use crate::StationRow;

    fn projection() -> Arc<MemoryProjection> {
        Arc::new(MemoryProjection::new(
            <StationIndex as held_projection::Model>::SHAPE
                .expect("the stations keep a projection"),
        ))
    }

    fn opened(store: &Arc<MemoryProjection>) -> StationIndexes {
        StationIndexes::stored(None, store.clone()).unwrap()
    }

    fn hand(index: &StationIndexes, books: &[EventBook]) {
        for one in books {
            ready(index.dispatch(&ProjectRequest {
                resequenced: false,
                events: Some(one.clone()),
            }))
            .unwrap();
        }
    }

    fn story() -> Vec<EventBook> {
        vec![
            on("amber", STATION_DOMAIN, 0, vec![host("amber")]),
            on(
                "jade",
                STATION_DOMAIN,
                0,
                vec![
                    attached("jade", StationKind::Host, "amber"),
                    released("jade"),
                ],
            ),
        ]
    }

    fn answers(index: &StationIndexes) -> (Option<StationRow>, Option<StationRow>) {
        let index = index.index();
        (index.site("amber"), index.site("jade"))
    }

    /// A restart restores the stations from the rows, and its catch-up resumes from the marks.
    #[test]
    fn test_a_restart_restores_the_stations_without_a_refold_from_0() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        assert!(live(&restarted.index(), "amber"));
        let marks = ready(
            restarted
                .positions()
                .expect("a stored index has positions")
                .marks("station-index"),
        )
        .unwrap();
        assert_eq!(marks.len(), 2);
    }

    /// A restored index answers as a refold from 0 does, and folds on as one does.
    #[test]
    fn test_a_restored_index_equals_a_refold_from_0_and_folds_on_as_it_does() {
        let store = projection();
        hand(&opened(&store), &story());
        let restored = opened(&store);
        let refolded = StationIndexes::default();
        hand(&refolded, &story());
        assert_eq!(answers(&restored), answers(&refolded));
        let more = [on("amber", STATION_DOMAIN, 1, vec![revoked("amber")])];
        hand(&restored, &more);
        hand(&refolded, &more);
        assert_eq!(answers(&restored), answers(&refolded));
        assert!(!live(&restored.index(), "amber"));
        assert_eq!(answers(&opened(&store)), answers(&refolded));
    }

    /// The same books handed again fold nothing twice: a released station is not attached again
    /// by its attach being handed a second time.
    #[test]
    fn test_books_handed_again_fold_nothing_twice() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let once = answers(&restarted);
        hand(&restarted, &story());
        assert_eq!(answers(&restarted), once);
        assert!(!live(&restarted.index(), "jade"));
    }

    /// A purged stream's row is deleted, and its site leaves the lookup.
    #[test]
    fn test_a_purged_station_is_forgotten_by_the_rows() {
        let store = projection();
        let live_index = opened(&store);
        hand(&live_index, &story());
        let mut closed = on("amber", STATION_DOMAIN, 0, vec![]);
        closed
            .pages
            .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
        closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(2));
        hand(&live_index, &[closed]);
        assert!(live_index.index().site("amber").is_none());
        assert!(opened(&store).index().site("amber").is_none());
    }
}
