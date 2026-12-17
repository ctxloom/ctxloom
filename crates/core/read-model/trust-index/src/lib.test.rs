//! The trust index (step 8 U1): a project's trust folded from its stream,
//! listed only while it is trusted, and answered as its resource.

use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Payload, ProjectorHandler, Timestamp};
use trust::{trust_root, Actor, TrustEvent, TrustGranted, TrustRevoked, TRUST_DOMAIN};

use crate::{caught_up, TrustIndex, TrustIndexes, TrustRow};

fn name(harp: &str) -> String {
    format!("projects/{harp}/trust")
}

fn granted(harp: &str, user: &str) -> TrustEvent {
    TrustEvent::TrustGranted(TrustGranted {
        name: name(harp),
        project_id: format!("id-{harp}"),
        actor: Actor {
            user: user.to_string(),
        },
        etag: "e-1".to_string(),
    })
}

fn revoked(harp: &str, user: &str) -> TrustEvent {
    TrustEvent::TrustRevoked(TrustRevoked {
        name: name(harp),
        project_id: format!("id-{harp}"),
        actor: Actor {
            user: user.to_string(),
        },
    })
}

/// The trust stream of `harp`: `events` from `first` on, each recorded at
/// its sequence's second.
fn on(harp: &str, domain: &str, first: u64, events: Vec<TrustEvent>) -> EventBook {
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
            root: Some(trust_root(&name(harp))),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

fn at(seconds: i64) -> Option<Timestamp> {
    Some(Timestamp { seconds, nanos: 0 })
}

/// A granted trust is listed as trusted, with the granting user and the time it was recorded.
#[test]
fn a_granted_trust_is_trusted_now_with_its_user_and_when_it_was_granted() {
    let mut index = TrustIndex::new();
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![granted("amber", "alice")],
        ))
        .unwrap();
    let row = TrustRow {
        name: name("amber"),
        project_id: "id-amber".to_string(),
        trusted: true,
        user: "alice".to_string(),
        grant_time: at(1000),
    };
    assert_eq!(index.named(&name("amber")), Some(row.clone()));
    assert_eq!(index.trusted_now(), vec![row]);
}

/// A revoked trust drops out of the trusted list but is still found by name, naming who revoked it and with no grant time.
#[test]
fn a_revoked_trust_is_not_listed_and_says_who_took_it_back() {
    let mut index = TrustIndex::new();
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![granted("amber", "alice")],
        ))
        .unwrap();
    index
        .project(&on("amber", TRUST_DOMAIN, 1, vec![revoked("amber", "bob")]))
        .unwrap();
    assert_eq!(index.trusted_now(), vec![]);
    let row = index.named(&name("amber")).unwrap();
    assert!(!row.trusted);
    assert_eq!(row.user, "bob");
    assert_eq!(row.grant_time, None);
}

/// A trust granted again after a revoke is listed with the time of the new grant, not the first.
#[test]
fn a_trust_granted_again_is_listed_with_its_new_time() {
    let mut index = TrustIndex::new();
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![
                granted("amber", "alice"),
                revoked("amber", "alice"),
                granted("amber", "alice"),
            ],
        ))
        .unwrap();
    assert_eq!(index.trusted_now()[0].grant_time, at(1002));
}

/// The trusted are listed in name order whatever order their streams were folded in.
#[test]
fn the_trusted_are_listed_by_name_whatever_order_they_came_in() {
    let mut index = TrustIndex::new();
    for harp in ["cedar", "amber", "birch"] {
        index
            .project(&on(harp, TRUST_DOMAIN, 0, vec![granted(harp, "alice")]))
            .unwrap();
    }
    let names: Vec<String> = index.trusted_now().into_iter().map(|r| r.name).collect();
    assert_eq!(names, [name("amber"), name("birch"), name("cedar")]);
}

/// A tombstone closes the trust stream, so the project holds no trust afterwards.
#[test]
fn a_tombstone_closes_the_stream() {
    let mut index = TrustIndex::new();
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![granted("amber", "alice")],
        ))
        .unwrap();
    // The stream purged: its tombstone closes it, and it holds no trust.
    let mut again = on("amber", TRUST_DOMAIN, 1, vec![]);
    again
        .pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    again.next_sequence = Some(angzarr_embedded::v1::Sequence::at(2));
    index.project(&again).unwrap();
    assert_eq!(index.named(&name("amber")), None);
}

/// A book from a domain other than trust is ignored.
#[test]
fn another_domains_book_is_none_of_its() {
    let mut index = TrustIndex::new();
    index
        .project(&on("amber", "sessions", 0, vec![granted("amber", "alice")]))
        .unwrap();
    assert_eq!(index.trusted_now(), vec![]);
    assert_eq!(index.named(&name("amber")), None);
}

/// A project that was never granted trust is not found by name.
#[test]
fn nothing_is_named_that_was_never_granted() {
    let index = TrustIndex::new();
    assert_eq!(index.named(&name("amber")), None);
}

/// The projection answers a stream's trust as the `Trust` resource message (name, trusted flag, actor, grant time) under the projector's name.
#[test]
fn the_projection_is_the_streams_trust_as_its_resource() {
    use prost::Message as _;
    let model = TrustIndexes::default();
    let view = ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![granted("amber", "alice")],
        )),
    }))
    .unwrap()
    .projection
    .expect("a view");
    assert_eq!(
        view.type_url,
        <daemon_proto::v1::Trust as prost::Name>::type_url()
    );
    let trust = daemon_proto::v1::Trust::decode(view.value.as_ref()).unwrap();
    assert_eq!(trust.name, name("amber"));
    assert!(trust.trusted);
    assert_eq!(trust.actor, "alice");
    assert_eq!(trust.grant_time.map(|t| t.seconds), Some(1000));
    assert_eq!(model.name(), "trust-index");
    assert_eq!(model.index().trusted_now().len(), 1);
    let _ = caught_up(model);
}

/// A stream the index holds nothing of has no view.
#[test]
fn a_stream_it_holds_nothing_of_has_no_view() {
    use held_projection::Model as _;
    let index = TrustIndex::new();
    let cover = Cover {
        aggregate: TRUST_DOMAIN.to_string(),
        root: Some(trust_root(&name("amber"))),
        edition: None,
    };
    assert!(index.view(&cover).is_none());
}

/// A launch asks whether its project, by id (a worktree shares its primary's), is trusted now: yes only while a grant stands, never for an unknown or empty id.
#[test]
fn a_project_is_trusted_by_its_id_only_while_its_trust_stands() {
    let mut index = TrustIndex::new();
    assert!(!index.trusts("id-amber"));
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            0,
            vec![granted("amber", "alice")],
        ))
        .unwrap();
    assert!(index.trusts("id-amber"));
    assert!(!index.trusts("id-birch"));
    assert!(!index.trusts(""));
    index
        .project(&on(
            "amber",
            TRUST_DOMAIN,
            1,
            vec![revoked("amber", "alice")],
        ))
        .unwrap();
    assert!(!index.trusts("id-amber"));
}

// ------------------------------------------------------ the index kept in its projection

mod kept {
    use std::sync::Arc;

    use projection_ports::MemoryProjection;

    use super::*;

    fn projection() -> Arc<MemoryProjection> {
        Arc::new(MemoryProjection::new(
            <TrustIndex as held_projection::Model>::SHAPE.expect("the trusts keep a projection"),
        ))
    }

    fn opened(store: &Arc<MemoryProjection>) -> TrustIndexes {
        TrustIndexes::stored(None, store.clone()).unwrap()
    }

    fn hand(index: &TrustIndexes, books: &[EventBook]) {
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
            on("amber", TRUST_DOMAIN, 0, vec![granted("amber", "ben")]),
            on("jade", TRUST_DOMAIN, 0, vec![granted("jade", "ben")]),
            on("jade", TRUST_DOMAIN, 1, vec![revoked("jade", "ana")]),
        ]
    }

    fn answers(index: &TrustIndexes) -> (Vec<TrustRow>, Option<TrustRow>, bool) {
        let index = index.index();
        (
            index.trusted_now(),
            index.named(&name("jade")),
            index.trusts("id-amber"),
        )
    }

    /// A restart restores the trusts from the rows, and its catch-up resumes from the marks.
    #[test]
    fn test_a_restart_restores_the_trusts_without_a_refold_from_0() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        assert!(restarted.index().trusts("id-amber"));
        assert!(!restarted.index().trusts("id-jade"));
        let marks = ready(
            restarted
                .positions()
                .expect("a stored index has positions")
                .marks("trust-index"),
        )
        .unwrap();
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().any(|(_, next)| *next == 2), "{marks:?}");
    }

    /// A restored index answers as a refold from 0 does, and folds on as one does.
    #[test]
    fn test_a_restored_index_equals_a_refold_from_0_and_folds_on_as_it_does() {
        let store = projection();
        hand(&opened(&store), &story());
        let restored = opened(&store);
        let refolded = TrustIndexes::default();
        hand(&refolded, &story());
        assert_eq!(answers(&restored), answers(&refolded));
        let more = [on("jade", TRUST_DOMAIN, 2, vec![granted("jade", "zed")])];
        hand(&restored, &more);
        hand(&refolded, &more);
        assert_eq!(answers(&restored), answers(&refolded));
        assert_eq!(answers(&opened(&store)), answers(&refolded));
    }

    /// The same books handed again fold nothing twice: a trust revoked stays revoked, and its
    /// grant is not folded again over the revocation.
    #[test]
    fn test_books_handed_again_fold_nothing_twice() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let once = answers(&restarted);
        hand(&restarted, &story());
        assert_eq!(answers(&restarted), once);
        assert!(!restarted.index().trusts("id-jade"));
    }

    /// A purged stream's row is deleted.
    #[test]
    fn test_a_purged_trust_is_forgotten_by_the_rows() {
        let store = projection();
        let live = opened(&store);
        hand(&live, &story());
        let mut closed = on("amber", TRUST_DOMAIN, 0, vec![]);
        closed
            .pages
            .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
        closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(2));
        hand(&live, &[closed]);
        assert!(!live.index().trusts("id-amber"));
        assert!(!opened(&store).index().trusts("id-amber"));
    }
}
