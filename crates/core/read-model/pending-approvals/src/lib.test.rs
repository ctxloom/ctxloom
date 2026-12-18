//! The pending approvals (step 8 U4): an ask folded from its run, listed
//! under its root's project while it waits, and answered as its resource.

use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Payload, ProjectorHandler, Timestamp};
use runs::{
    claude_options, AskAnswered, AskExpired, AskWithdrawn, OptionKind, Requester as SessionRef,
    RunAskSettled, RunAskSettledOutcome, RunAsked, RunEvent, RUN_DOMAIN as APPROVALS_DOMAIN,
};

use crate::{caught_up, ApprovalIndex, PendingApprovals, State};

fn reference(session: &str) -> SessionRef {
    SessionRef {
        project_id: "p-amber".to_string(),
        session: session.to_string(),
    }
}

fn asked(ask: &str, root: &str, timeout: u32) -> RunEvent {
    RunEvent::RunAsked(RunAsked {
        request_id: format!("toolu-{ask}"),
        ask_id: ask.to_string(),
        child: reference("c-1"),
        engine: "claude-code".to_string(),
        root: reference("root-1"),
        tool_name: "Bash".to_string(),
        input_excerpt: r#"{"command":"rm -rf build/"}"#.to_string(),
        input_bytes: 26,
        input_sha256: "abc".to_string(),
        timeout_seconds: timeout,
        options: claude_options("Bash", r#"{"command":"rm -rf build/"}"#),
        name: format!("projects/amber/approvals/{ask}"),
        child_name: "projects/amber/sessions/brisk".to_string(),
        root_name: format!("projects/amber/sessions/{root}"),
        grant: None,
    })
}

/// The stream `n`: `events` from `first` on, each recorded at 1000 plus its
/// sequence plus `n`.
/// A book a purge's tombstone at `at` opens, then `events` after it.
fn after_tombstone(n: u8, domain: &str, at: u64, events: Vec<RunEvent>) -> EventBook {
    let mut after = on(n, domain, at + 1, events);
    after
        .pages
        .insert(0, angzarr_embedded::angzarr_ports::tombstone::page(at));
    let last = after
        .pages
        .last()
        .and_then(|p| p.sequence)
        .map_or(at + 1, |s| s.sequence + 1);
    after.next_sequence = Some(angzarr_embedded::v1::Sequence::at(last));
    after
}

fn on(n: u8, domain: &str, first: u64, events: Vec<RunEvent>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, event)| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(event_page::Body::Event(event.to_any())),
            meta: Some(EventMeta {
                recorded_at: Some(Timestamp {
                    seconds: 1000 + sequence as i64 + i64::from(n),
                    nanos: 5,
                }),
                ..EventMeta::default()
            }),
        })
        .collect();
    let next = pages
        .last()
        .map_or(0, |p| p.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(cover(n, domain)),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

fn cover(n: u8, domain: &str) -> Cover {
    Cover {
        aggregate: domain.to_string(),
        root: Some(Uuid::from_bytes([n; 16])),
        edition: None,
    }
}

/// The uid of the ask `ask` of the run `n`: its run's root and its request id.
fn uid(n: u8, ask: &str) -> String {
    format!(
        "{}:toolu-{ask}",
        uuid::Uuid::from_bytes([n; 16]).hyphenated()
    )
}

/// What settles the ask `ask`.
fn answered(ask: &str, option: &str, kind: OptionKind, message: &str) -> RunEvent {
    RunEvent::RunAskSettled(RunAskSettled {
        request_id: format!("toolu-{ask}"),
        outcome: RunAskSettledOutcome::Answered(AskAnswered {
            option: option.to_string(),
            kind,
            message: message.to_string(),
        }),
    })
}

fn expired(ask: &str) -> RunEvent {
    RunEvent::RunAskSettled(RunAskSettled {
        request_id: format!("toolu-{ask}"),
        outcome: RunAskSettledOutcome::Expired(AskExpired {}),
    })
}

fn withdrawn(ask: &str) -> RunEvent {
    RunEvent::RunAskSettled(RunAskSettled {
        request_id: format!("toolu-{ask}"),
        outcome: RunAskSettledOutcome::Withdrawn(AskWithdrawn {
            reason: "r".to_string(),
        }),
    })
}

/// A fresh ask is listed as waiting with its tool, input, options, ask time and the expiry its timeout implies, and is found by uid and by the child's engine request id.
#[test]
fn an_ask_is_listed_waiting_with_what_it_asks_and_when_it_runs_out() {
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-a", "root", 300)],
        ))
        .unwrap();
    let row = index
        .named("projects/amber/approvals/ask-a")
        .expect("the ask");
    assert_eq!(row.uid, uid(1, "ask-a"));
    assert_eq!(row.state, State::Waiting);
    assert_eq!(
        row.ask_time,
        Some(Timestamp {
            seconds: 1001,
            nanos: 5
        })
    );
    assert_eq!(
        row.expire_time(),
        Some(Timestamp {
            seconds: 1301,
            nanos: 5
        })
    );
    let resource = row.resource();
    assert_eq!(resource.name, "projects/amber/approvals/ask-a");
    assert_eq!(resource.child, "projects/amber/sessions/brisk");
    assert_eq!(resource.root, "projects/amber/sessions/root");
    assert_eq!(resource.engine, "claude-code");
    assert_eq!(resource.tool_name, "Bash");
    assert!(resource.input_excerpt.contains("rm -rf build/"));
    assert_eq!(resource.state, "waiting");
    assert_eq!(resource.uid, uid(1, "ask-a"));
    assert_eq!(resource.timeout_seconds, 300);
    assert_eq!(resource.ask_time.map(|t| t.seconds), Some(1001));
    assert_eq!(resource.expire_time.map(|t| t.seconds), Some(1301));
    let options: Vec<(&str, &str, &str)> = resource
        .options
        .iter()
        .map(|o| (o.id.as_str(), o.kind.as_str(), o.rule.as_str()))
        .collect();
    assert_eq!(
        options,
        [
            ("allow-once", "allow_once", ""),
            ("allow-session", "allow_session", "Bash(rm -rf build/)"),
            ("allow-always", "allow_always", "Bash(rm -rf build/)"),
            ("deny", "reject_once", ""),
        ]
    );
    assert_eq!(index.by_uid(&uid(1, "ask-a")), Some(row.clone()));
    assert_eq!(index.asked_by("c-1", "toolu-ask-a"), Some(row));
    assert_eq!(index.asked_by("c-2", "toolu-ask-a"), None);
    assert_eq!(index.asked_by("c-1", "toolu-other"), None);
}

/// An answered ask records the chosen option, its kind and the message, and drops out of the waiting-only listing but stays in the full one.
#[test]
fn an_answered_ask_says_its_option_and_message_and_waits_no_more() {
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![
                asked("ask-a", "root", 300),
                answered("ask-a", "deny", OptionKind::RejectOnce, "not yet"),
            ],
        ))
        .unwrap();
    let row = index.by_uid(&uid(1, "ask-a")).unwrap();
    assert_eq!(row.state, State::Answered);
    assert_eq!(row.option, "deny");
    assert_eq!(row.option_kind, "reject_once");
    assert_eq!(row.message, "not yet");
    let resource = row.resource();
    assert_eq!(resource.state, "answered");
    assert_eq!(resource.option, "deny");
    assert_eq!(resource.option_kind, "reject_once");
    assert_eq!(resource.message, "not yet");
    assert_eq!(index.listed("projects/amber", None, true), vec![]);
    assert_eq!(index.listed("projects/amber", None, false).len(), 1);
}

/// Expiry and withdrawal each settle an ask with their own state, and a settled ask is no longer listed as waiting.
#[test]
fn an_expired_or_withdrawn_ask_is_settled_so() {
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-a", "root", 0), expired("ask-a")],
        ))
        .unwrap();
    index
        .project(&on(
            2,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-b", "root", 300)],
        ))
        .unwrap();
    index
        .project(&on(2, APPROVALS_DOMAIN, 1, vec![withdrawn("ask-b")]))
        .unwrap();
    assert_eq!(
        index.by_uid(&uid(1, "ask-a")).unwrap().state,
        State::Expired
    );
    assert_eq!(
        index.by_uid(&uid(2, "ask-b")).unwrap().state,
        State::Withdrawn
    );
    assert_eq!(
        index.by_uid(&uid(1, "ask-a")).unwrap().resource().state,
        "expired"
    );
    assert_eq!(
        index.by_uid(&uid(2, "ask-b")).unwrap().resource().state,
        "withdrawn"
    );
    assert_eq!(index.listed("projects/amber", None, true), vec![]);
}

/// A project's asks are listed oldest first, can be narrowed to one root session, never include another project's asks, and a project name is matched whole, not by prefix.
#[test]
fn the_listing_is_a_projects_asks_oldest_first_and_narrows_to_a_root() {
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            3,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-c", "steady", 300)],
        ))
        .unwrap();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-b", "root", 300)],
        ))
        .unwrap();
    let mut elsewhere = asked("ask-z", "root", 300);
    if let RunEvent::RunAsked(a) = &mut elsewhere {
        a.name = "projects/birch/approvals/ask-z".to_string();
    }
    let other = on(2, APPROVALS_DOMAIN, 0, vec![elsewhere]);
    index.project(&other).unwrap();
    let names = |rows: Vec<crate::ApprovalRow>| -> Vec<String> {
        rows.into_iter().map(|r| r.name).collect()
    };
    assert_eq!(
        names(index.listed("projects/amber", None, true)),
        [
            "projects/amber/approvals/ask-b",
            "projects/amber/approvals/ask-c"
        ]
    );
    assert_eq!(
        names(index.listed(
            "projects/amber",
            Some("projects/amber/sessions/steady"),
            true
        )),
        ["projects/amber/approvals/ask-c"]
    );
    assert_eq!(
        names(index.listed("projects/birch", None, false)),
        ["projects/birch/approvals/ask-z"]
    );
    assert_eq!(
        names(index.listed("projects/amb", None, false)),
        Vec::<String>::new()
    );
}

/// Asks recorded at the same instant are ordered by name, so the listing is stable.
#[test]
fn asks_asked_at_once_are_listed_by_name() {
    let mut index = ApprovalIndex::new();
    for (n, ask) in [(1, "ask-b"), (1, "ask-a")] {
        let mut book = on(n, APPROVALS_DOMAIN, 0, vec![asked(ask, "root", 300)]);
        book.cover = Some(cover(if ask == "ask-a" { 9 } else { 8 }, APPROVALS_DOMAIN));
        index.project(&book).unwrap();
    }
    let names: Vec<String> = index
        .listed("projects/amber", None, true)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(
        names,
        [
            "projects/amber/approvals/ask-a",
            "projects/amber/approvals/ask-b"
        ]
    );
}

/// A name that two pending asks share is widened for the later one when listed
/// (`-2`); an ask is also named by its full uid, which never collides.
#[test]
fn two_pending_asks_of_one_name_are_widened_when_listed_and_either_is_named_in_full() {
    let mut index = ApprovalIndex::new();
    for (n, ask_request) in [(1u8, "a"), (2, "b")] {
        let mut event = asked("ask-tidy-wren", "root", 300);
        if let RunEvent::RunAsked(a) = &mut event {
            a.request_id = format!("toolu-{ask_request}");
        }
        index
            .project(&on(n, APPROVALS_DOMAIN, 0, vec![event]))
            .unwrap();
    }
    let listed = index.listed("projects/amber", None, true);
    let names: Vec<&str> = listed.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "projects/amber/approvals/ask-tidy-wren",
            "projects/amber/approvals/ask-tidy-wren-2"
        ]
    );
    // Either listed name finds its own ask.
    let first = index
        .named("projects/amber/approvals/ask-tidy-wren")
        .unwrap();
    let second = index
        .named("projects/amber/approvals/ask-tidy-wren-2")
        .unwrap();
    assert_eq!(first.engine_request_id, "toolu-a");
    assert_eq!(second.engine_request_id, "toolu-b");
    assert_eq!(second.name, "projects/amber/approvals/ask-tidy-wren-2");
    // The full uid always works, and keeps working once the ask is settled and unwidened.
    let by_uid = format!("projects/amber/approvals/{}", second.uid);
    assert_eq!(index.named(&by_uid).unwrap().engine_request_id, "toolu-b");
    let mut settle = answered("tidy-wren", "deny", OptionKind::RejectOnce, "");
    if let RunEvent::RunAskSettled(s) = &mut settle {
        s.request_id = "toolu-b".to_string();
    }
    index
        .project(&on(2, APPROVALS_DOMAIN, 1, vec![settle]))
        .unwrap();
    assert_eq!(index.named(&by_uid).unwrap().state, State::Answered);
    // The settled ask no longer holds a widened name, and the survivor keeps the plain one.
    let after: Vec<String> = index
        .listed("projects/amber", None, true)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(after, ["projects/amber/approvals/ask-tidy-wren"]);
}

/// A tombstone drops the stream's ask, a book from another domain is ignored, and a settling event on a stream holding no ask changes nothing.
#[test]
fn a_tombstone_closes_the_stream_and_another_domains_is_ignored() {
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-a", "root", 300)],
        ))
        .unwrap();
    index
        .project(&after_tombstone(1, APPROVALS_DOMAIN, 1, vec![]))
        .unwrap();
    assert_eq!(index.by_uid(&uid(1, "ask-a")), None);
    index
        .project(&on(1, "sessions", 0, vec![asked("ask-a", "root", 300)]))
        .unwrap();
    assert_eq!(index.by_uid(&uid(1, "ask-a")), None);
    // A settling event on a stream it holds no ask of changes nothing.
    index
        .project(&on(
            4,
            APPROVALS_DOMAIN,
            1,
            vec![
                expired("ask-a"),
                withdrawn("ask-a"),
                answered("ask-a", "deny", OptionKind::RejectOnce, ""),
            ],
        ))
        .unwrap();
    assert_eq!(index.by_uid(&uid(4, "ask-a")), None);
}

/// Each ask state is worded exactly as the API's resource states it.
#[test]
fn a_state_is_worded_as_the_api_says_it() {
    assert_eq!(State::Waiting.word(), "waiting");
    assert_eq!(State::Answered.word(), "answered");
    assert_eq!(State::Expired.word(), "expired");
    assert_eq!(State::Withdrawn.word(), "withdrawn");
}

/// The projection answers a stream's ask as the `Approval` resource message under the projector's name, and an empty index has no view.
#[test]
fn the_projection_is_the_streams_ask_as_its_resource() {
    use held_projection::Model as _;
    use prost::Message as _;
    let model = PendingApprovals::default();
    let view = ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-a", "root", 300)],
        )),
    }))
    .unwrap()
    .projection
    .expect("a view");
    assert_eq!(
        view.type_url,
        <daemon_proto::v1::Approval as prost::Name>::type_url()
    );
    let approval = daemon_proto::v1::Approval::decode(view.value.as_ref()).unwrap();
    assert_eq!(approval.name, "projects/amber/approvals/ask-a");
    assert_eq!(model.name(), "pending-approvals");
    assert_eq!(model.index().listed("projects/amber", None, true).len(), 1);
    assert!(ApprovalIndex::new()
        .view(&cover(1, APPROVALS_DOMAIN))
        .is_none());
    let _ = caught_up(model);
}

/// One run holds several asks, each its own row by its request id; settling one leaves the
/// other waiting, and the stream's view is the ask it last changed.
#[test]
fn a_run_holds_many_asks_and_its_view_is_the_one_it_last_changed() {
    use held_projection::Model as _;
    let mut index = ApprovalIndex::new();
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![
                asked("ask-a", "root", 300),
                asked("ask-b", "root", 300),
                answered("ask-a", "allow-once", OptionKind::AllowOnce, ""),
            ],
        ))
        .unwrap();
    assert_eq!(
        index.by_uid(&uid(1, "ask-a")).unwrap().state,
        State::Answered
    );
    assert_eq!(
        index.by_uid(&uid(1, "ask-b")).unwrap().state,
        State::Waiting
    );
    let view = index.view(&cover(1, APPROVALS_DOMAIN)).expect("a view");
    let approval =
        <daemon_proto::v1::Approval as prost::Message>::decode(view.value.as_ref()).unwrap();
    assert_eq!(approval.name, "projects/amber/approvals/ask-a");
    index
        .project(&after_tombstone(1, APPROVALS_DOMAIN, 3, vec![]))
        .unwrap();
    assert_eq!(
        index.by_uid(&uid(1, "ask-b")),
        None,
        "a tombstone drops all its asks"
    );
    assert!(index.view(&cover(1, APPROVALS_DOMAIN)).is_none());
}

/// A session whose child or root has an ask unanswered is waiting for a
/// person; once the ask is answered, it waits no more.
#[test]
fn test_a_session_is_waited_for_while_an_ask_on_it_is_unanswered() {
    let mut index = ApprovalIndex::new();
    assert!(!index.waiting_for("c-1"));
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            0,
            vec![asked("ask-a", "root", 300)],
        ))
        .unwrap();
    assert!(index.waiting_for("c-1"), "the asking child");
    assert!(index.waiting_for("root-1"), "the root it asks under");
    assert!(!index.waiting_for("other"));
    index
        .project(&on(
            1,
            APPROVALS_DOMAIN,
            1,
            vec![answered("ask-a", "deny", OptionKind::RejectOnce, "")],
        ))
        .unwrap();
    assert!(!index.waiting_for("c-1"));
}

// ------------------------------------------------------ the index kept in its projection

mod kept {
    use std::sync::Arc;

    use projection_ports::MemoryProjection;

    use super::*;
    use crate::ApprovalRow;

    fn projection() -> Arc<MemoryProjection> {
        Arc::new(MemoryProjection::new(
            <ApprovalIndex as held_projection::Model>::SHAPE
                .expect("the approvals keep a projection"),
        ))
    }

    fn opened(store: &Arc<MemoryProjection>) -> PendingApprovals {
        PendingApprovals::stored(None, store.clone()).unwrap()
    }

    fn hand(index: &PendingApprovals, books: &[EventBook]) {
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
            on(
                1,
                APPROVALS_DOMAIN,
                0,
                vec![asked("a", "r1", 300), asked("b", "r1", 60)],
            ),
            on(
                1,
                APPROVALS_DOMAIN,
                2,
                vec![answered("a", "allow-once", OptionKind::AllowOnce, "ok")],
            ),
            on(2, APPROVALS_DOMAIN, 0, vec![asked("c", "r2", 30)]),
        ]
    }

    fn answers(index: &PendingApprovals) -> (Vec<ApprovalRow>, bool) {
        let index = index.index();
        let mut rows: Vec<ApprovalRow> = ["a", "b", "c"]
            .iter()
            .flat_map(|ask| {
                index
                    .by_uid(&uid(1, ask))
                    .into_iter()
                    .chain(index.by_uid(&uid(2, ask)))
            })
            .collect();
        rows.sort_by(|x, y| x.name.cmp(&y.name));
        (rows, index.waiting_for("c-1"))
    }

    /// A restart restores the asks from the rows, and its catch-up resumes from the marks.
    #[test]
    fn test_a_restart_restores_the_asks_without_a_refold_from_0() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let (rows, waiting) = answers(&restarted);
        assert_eq!(rows.len(), 3);
        assert!(waiting);
        let marks = ready(
            restarted
                .positions()
                .expect("a stored index has positions")
                .marks("pending-approvals"),
        )
        .unwrap();
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().any(|(_, next)| *next == 3), "{marks:?}");
    }

    /// A restored index answers as a refold from 0 does, and folds on as one does: the options,
    /// the asking time and the settled state come back as folded.
    #[test]
    fn test_a_restored_index_equals_a_refold_from_0_and_folds_on_as_it_does() {
        let store = projection();
        hand(&opened(&store), &story());
        let restored = opened(&store);
        let refolded = PendingApprovals::default();
        hand(&refolded, &story());
        assert_eq!(answers(&restored), answers(&refolded));
        let more = [on(1, APPROVALS_DOMAIN, 3, vec![expired("b")])];
        hand(&restored, &more);
        hand(&refolded, &more);
        assert_eq!(answers(&restored), answers(&refolded));
        assert_eq!(
            restored.index().by_uid(&uid(1, "b")).unwrap().state,
            State::Expired
        );
        assert_eq!(answers(&opened(&store)), answers(&refolded));
    }

    /// The same books handed again fold nothing twice: an answered ask is not asked again.
    #[test]
    fn test_books_handed_again_fold_nothing_twice() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let once = answers(&restarted);
        hand(&restarted, &story());
        assert_eq!(answers(&restarted), once);
        assert_eq!(
            restarted.index().by_uid(&uid(1, "a")).unwrap().state,
            State::Answered
        );
    }

    /// A purged run's asks are deleted from the rows.
    #[test]
    fn test_a_purged_run_is_forgotten_by_the_rows() {
        let store = projection();
        let live = opened(&store);
        hand(&live, &story());
        hand(&live, &[after_tombstone(2, APPROVALS_DOMAIN, 1, vec![])]);
        assert!(live.index().by_uid(&uid(2, "c")).is_none());
        assert!(opened(&store).index().by_uid(&uid(2, "c")).is_none());
        assert!(opened(&store).index().by_uid(&uid(1, "a")).is_some());
    }
}
