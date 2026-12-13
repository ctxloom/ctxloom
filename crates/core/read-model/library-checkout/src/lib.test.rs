//! The checkouts: each tree folded from its stream with the domain's own
//! fold, each path's etag the content id the record holds there, answered as
//! the domain's state message.

use angzarr_embedded::angzarr_proto::v1::{
    event_meta::Causation, EventMeta, FactCause, FactOrigin,
};
use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Payload, ProjectorHandler};
use library_tree::{
    tree_root, Change, ChangeStatus, DirtyPath, External, LibraryEvent, StepApplied, TreeKind,
    TreeObserved, LIBRARY_DOMAIN,
};

use crate::{caught_up, LibraryCheckout, LibraryCheckouts};

const TREE: &str = "projects/amber-quiet-heron/checkouts/brisk-copper-moth/library";
const FILE: &str = "content/bundles/v2/demo/fragments/example.md";

fn observed(baseline: bool, changes: &[(&str, &str)]) -> LibraryEvent {
    LibraryEvent::TreeObserved(TreeObserved {
        name: TREE.to_string(),
        external: Some(External {
            head_before: "h-0".to_string(),
            head_after: "h-1".to_string(),
        }),
        intended: None,
        changes: changes
            .iter()
            .map(|(path, oid)| Change {
                path: path.to_string(),
                status: ChangeStatus::Modified,
                from_oid: String::new(),
                to_oid: oid.to_string(),
                from_path: String::new(),
            })
            .collect(),
        dirty_after: changes
            .iter()
            .map(|(path, oid)| DirtyPath {
                path: path.to_string(),
                oid: oid.to_string(),
            })
            .collect(),
        tree_after: "t-1".to_string(),
        baseline,
        contents: Vec::new(),
    })
}

/// The tree's stream: `events` from `first` on, each caused by the fact
/// `obs:<sequence>`.
/// A book a purge's tombstone at `at` opens, then `events` after it: what a
/// stream purged and written again hands a reader.
fn after_tombstone(domain: &str, at: u64, events: Vec<LibraryEvent>) -> EventBook {
    let mut after = on(domain, at + 1, events);
    after
        .pages
        .insert(0, angzarr_embedded::angzarr_ports::tombstone::page(at));
    after.next_sequence = after.pages.last().map_or(at + 1, |p| p.sequence + 1);
    after
}

fn on(domain: &str, first: u64, events: Vec<LibraryEvent>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, event)| EventPage {
            sequence,
            body: Some(event_page::Body::Event(event.to_any())),
            meta: Some(EventMeta {
                causation: Some(Causation::Fact(FactCause {
                    command_id: None,
                    origin: Some(FactOrigin {
                        external_id: format!("obs:{sequence}"),
                        description: String::new(),
                    }),
                })),
                ..EventMeta::default()
            }),
        })
        .collect();
    let next = pages.last().map_or(0, |p| p.sequence + 1);
    EventBook {
        cover: Some(Cover {
            domain: domain.to_string(),
            root: Some(tree_root(TREE)),
            edition: None,
        }),
        pages,
        next_sequence: next,
        snapshot: None,
        ..Default::default()
    }
}

/// A tree is folded from its stream with the domain's own fold: head and last cause come from the latest observation, each path's etag is the content id the record holds there, and a path or tree the record knows nothing of answers the empty etag or none.
#[test]
fn a_tree_is_folded_from_its_stream_each_path_at_its_last_events_sequence() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(LIBRARY_DOMAIN, 0, vec![observed(true, &[])]))
        .unwrap();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            1,
            vec![observed(false, &[(FILE, "f1")])],
        ))
        .unwrap();
    let root = tree_root(TREE);
    let tree = model.tree(&root).expect("held");
    assert_eq!(tree.name, TREE);
    assert_eq!(tree.kind, Some(TreeKind::Checkout));
    assert_eq!(tree.head, "h-1");
    assert_eq!(tree.last_cause, "obs:1");
    assert_eq!(model.etag(&root, FILE).as_deref(), Some("f1"));
    assert_eq!(
        model.etag(&root, "config.yaml"),
        Some(library_tree::etag_of(&[])),
        "a path the record holds nothing at"
    );
    assert_eq!(model.etag(&tree_root("users/me/library"), FILE), None);
}

/// The id the record holds for one FILE is answered by its tree's name and path, and none for
/// a tree never observed, a path the record holds nothing at, or a directory (which holds
/// files, not an id of its own).
#[test]
fn a_files_recorded_id_is_answered_by_tree_and_path_and_none_when_the_record_holds_no_file_there() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![observed(true, &[(FILE, "f1"), ("dir/inner.yaml", "i1")])],
        ))
        .unwrap();
    assert_eq!(model.file_id(TREE, FILE).as_deref(), Some("f1"));
    assert_eq!(model.file_id(TREE, "config.yaml"), None, "no file there");
    assert_eq!(model.file_id(TREE, "dir"), None, "a directory has no id");
    assert_eq!(
        model.file_id("users/me/library", FILE),
        None,
        "never observed"
    );
}

/// An applied step moves its paths' etags exactly as the aggregate's own fold does, so the checkout agrees with the domain on what a path holds.
#[test]
fn a_step_applied_moves_its_paths_etags_as_the_aggregates_fold_does() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![
                observed(true, &[]),
                LibraryEvent::StepApplied(StepApplied {
                    request_id: "r-1".to_string(),
                    step: 0,
                    observed: vec![DirtyPath {
                        path: FILE.to_string(),
                        oid: "n".to_string(),
                    }],
                    ..Default::default()
                }),
            ],
        ))
        .unwrap();
    assert_eq!(model.etag(&tree_root(TREE), FILE).as_deref(), Some("n"));
}

/// A purge's tombstone closes the tree's stream, dropping the tree, and events after it start the tree afresh.
#[test]
fn a_tombstone_closes_the_stream_and_what_follows_starts_afresh() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![observed(true, &[(FILE, "f1")])],
        ))
        .unwrap();
    model
        .project(&after_tombstone(LIBRARY_DOMAIN, 9, vec![]))
        .unwrap();
    assert!(model.tree(&tree_root(TREE)).is_none());
    model
        .project(&on(LIBRARY_DOMAIN, 10, vec![observed(true, &[])]))
        .unwrap();
    assert!(model.tree(&tree_root(TREE)).unwrap().resources.is_empty());
}

/// A book from a domain other than the library's is ignored.
#[test]
fn another_domains_book_is_none_of_its() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on("trust", 0, vec![observed(true, &[])]))
        .unwrap();
    assert!(model.tree(&tree_root(TREE)).is_none());
}

/// The projection answers a tree as the domain's `LibraryState` message (name, baseline and per-path sequence and oid), under the projector's name.
#[test]
fn the_projection_is_the_trees_state_message() {
    use prost::Message as _;
    let model = LibraryCheckouts::default();
    let view = ready(model.dispatch(&ProjectRequest {
        events: Some(on(LIBRARY_DOMAIN, 0, vec![observed(true, &[(FILE, "f1")])])),
    }))
    .unwrap()
    .projection
    .expect("a view");
    assert_eq!(
        view.type_url,
        <library_domain_proto::v1::LibraryState as prost::Name>::type_url()
    );
    let state = library_domain_proto::v1::LibraryState::decode(view.value.as_slice()).unwrap();
    assert_eq!(state.name, TREE);
    assert_eq!(state.baseline_sequence, 0);
    assert_eq!(
        state
            .resources
            .get(FILE)
            .map(|r| (r.sequence, r.oid.as_str())),
        Some((0, "f1"))
    );
    assert_eq!(model.name(), "library-checkout");
    assert!(model.checkouts().tree(&tree_root(TREE)).is_some());
    let _ = caught_up(model);
}

/// A stream the checkout holds nothing of has no view.
#[test]
fn a_stream_it_holds_nothing_of_has_no_view() {
    use held_projection::Model as _;
    let model = LibraryCheckout::new();
    let cover = Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(TREE)),
        edition: None,
    };
    assert!(model.view(&cover).is_none());
}

fn intended(request: &str, steps: usize) -> LibraryEvent {
    let step = library_tree::Step {
        replace: Some(library_tree::ReplaceFile {
            foreign: false,
            name: TREE.to_string(),
            verb: "fragment edit".to_string(),
            path: FILE.to_string(),
            base_oid: String::new(),
            new_oid: "n".to_string(),
            evidence: library_tree::Evidence {
                tree_reads: true,
                plan_rejection: None,
                builtin: false,
                writer: String::new(),
            },
        }),
        create: None,
        trash: None,
        r#move: None,
        purge: None,
    };
    LibraryEvent::ChangeIntended(library_tree::ChangeIntended {
        intent: library_tree::Intent {
            foreign: Vec::new(),
            request_id: request.to_string(),
            verb: "fragment edit".to_string(),
            steps: vec![step; steps],
            base_cause: String::new(),
            done: 0,
            intended_at: Default::default(),
            writer: String::new(),
        },
    })
}

fn applied(request: &str, step: u32) -> LibraryEvent {
    LibraryEvent::StepApplied(StepApplied {
        request_id: request.to_string(),
        step,
        observed: Vec::new(),
        ..Default::default()
    })
}

/// An intent is looked up by its request id: pending with the count of steps done while steps remain, done once the last step is applied, and unknown for any other id.
#[test]
fn an_intent_is_known_by_its_request_id_pending_then_done() {
    use crate::End;
    let mut model = LibraryCheckout::new();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![observed(true, &[]), intended("r-1", 2), applied("r-1", 0)],
        ))
        .unwrap();
    let known = model.intent("r-1").expect("known");
    assert_eq!(known.end, End::Pending { done: 1 });
    assert_eq!(known.root, tree_root(TREE).value.to_vec());
    assert_eq!(known.intent.verb, "fragment edit");
    model
        .project(&on(LIBRARY_DOMAIN, 3, vec![applied("r-1", 1)]))
        .unwrap();
    assert_eq!(model.intent("r-1").map(|k| k.end), Some(End::Done));
    assert!(model.intent("r-2").is_none());
}

/// A failed change leaves its intent known as failed, and a tombstone closing the stream makes the checkout forget it.
#[test]
fn an_intent_failed_is_known_failed_and_a_stream_closed_by_a_tombstone_forgets_it() {
    use crate::End;
    let mut model = LibraryCheckout::new();
    let failed = LibraryEvent::ChangeFailed(library_tree::ChangeFailed {
        request_id: "r-1".to_string(),
        step: 0,
        ext_err_txt: "denied".to_string(),
    });
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![observed(true, &[]), intended("r-1", 1), failed],
        ))
        .unwrap();
    assert_eq!(model.intent("r-1").map(|k| k.end), Some(End::Failed));
    model
        .project(&after_tombstone(
            LIBRARY_DOMAIN,
            9,
            vec![observed(true, &[])],
        ))
        .unwrap();
    assert!(model.intent("r-1").is_none());
}

/// A bundle export is looked up by its request id with its bundle, source and destination, and a tombstone closing the stream makes the checkout forget it.
#[test]
fn an_export_is_known_by_its_request_id_with_what_it_answered() {
    let mut model = LibraryCheckout::new();
    let exported = LibraryEvent::BundleExported(library_tree::BundleExported {
        request_id: "r-9".to_string(),
        bundle: "demo".to_string(),
        source: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        destination: "/out/demo".to_string(),
    });
    model
        .project(&on(LIBRARY_DOMAIN, 0, vec![observed(true, &[]), exported]))
        .unwrap();
    let known = model.export("r-9").expect("known");
    assert_eq!(known.destination, "/out/demo");
    assert_eq!(
        known.source,
        "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml"
    );
    assert_eq!(known.bundle, "demo");
    assert!(model.export("r-8").is_none());
    model
        .project(&after_tombstone(
            LIBRARY_DOMAIN,
            9,
            vec![observed(true, &[])],
        ))
        .unwrap();
    assert!(model.export("r-9").is_none());
}

/// Every recorded change is logged once, in order, as a thin notice (tree, sequence, cause, paths with how each changed, and ctxloom's own request and verb); intents are not changes, a stream folded afresh logs nothing it logged before, and a cursor reads only what came after it.
#[test]
fn each_recorded_change_is_read_from_a_cursor_once_in_order() {
    let mut model = LibraryCheckout::new();
    let from = model.last();
    model
        .project(&on(
            LIBRARY_DOMAIN,
            0,
            vec![observed(true, &[(FILE, "a")]), intended("r-1", 1)],
        ))
        .unwrap();
    let applied = LibraryEvent::StepApplied(StepApplied {
        request_id: "r-1".to_string(),
        step: 0,
        observed: vec![
            DirtyPath {
                path: FILE.to_string(),
                oid: "b".to_string(),
            },
            DirtyPath {
                path: "content/bundles/v2/demo/fragments/new.md".to_string(),
                oid: "c".to_string(),
            },
        ],
        ..Default::default()
    });
    model
        .project(&on(LIBRARY_DOMAIN, 2, vec![applied]))
        .unwrap();
    let told: Vec<super::Recorded> = model.since(from);
    assert_eq!(told.len(), 2, "the intent is no change: {told:?}");
    let (first, second) = (&told[0], &told[1]);
    assert_eq!(first.tree, TREE);
    assert_eq!((first.at, first.sequence), (1, 0));
    assert_eq!(first.cause, "obs:0");
    assert_eq!(first.intended, None);
    assert_eq!(first.changes[0].path, FILE);
    assert_eq!(first.changes[0].status, "modified");
    assert_eq!((second.at, second.sequence), (2, 2));
    assert_eq!(
        second.intended,
        Some(("r-1".to_string(), "fragment edit".to_string()))
    );
    let statuses: Vec<(&str, &str)> = second
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.status.as_str()))
        .collect();
    assert_eq!(
        statuses,
        [
            (FILE, "modified"),
            ("content/bundles/v2/demo/fragments/new.md", "added")
        ]
    );
    // A cursor from now on reads only what is recorded from now on.
    let later = model.last();
    assert!(model.since(later).is_empty());
    // Folded afresh from sequence 0 (a catch-up): nothing is recorded again.
    model
        .project(&on(LIBRARY_DOMAIN, 0, vec![observed(true, &[(FILE, "a")])]))
        .unwrap();
    assert!(model.since(later).is_empty());
    // A later change is read from either cursor.
    model
        .project(&on(
            LIBRARY_DOMAIN,
            3,
            vec![observed(false, &[(FILE, "d")])],
        ))
        .unwrap();
    assert_eq!(model.since(later).len(), 1);
    assert_eq!(model.since(from).len(), 3);
}

/// The change log is a bounded ring that keeps only its most recent entries, so a long-lived daemon does not grow without limit.
#[test]
fn the_log_keeps_the_last_few_thousand_changes_and_no_more() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(LIBRARY_DOMAIN, 0, vec![observed(true, &[(FILE, "a")])]))
        .unwrap();
    for n in 1..=(super::LOG_KEPT as u64 + 10) {
        let oid = format!("o{n}");
        model
            .project(&on(
                LIBRARY_DOMAIN,
                n,
                vec![observed(false, &[(FILE, oid.as_str())])],
            ))
            .unwrap();
    }
    assert_eq!(model.since(0).len(), super::LOG_KEPT);
    assert_eq!(model.since(0).last().map(|r| r.at), Some(model.last()));
}

/// A watch whose cursor is older than the ring keeps is told it has a gap rather than being handed what is left as if it were everything; a cursor just before the oldest kept entry has missed nothing.
#[test]
fn a_cursor_older_than_the_log_keeps_is_a_gap_and_a_current_one_is_not() {
    let mut model = LibraryCheckout::new();
    model
        .project(&on(LIBRARY_DOMAIN, 0, vec![observed(true, &[(FILE, "a")])]))
        .unwrap();
    assert!(!model.gapped(0), "nothing dropped yet");
    for n in 1..=(super::LOG_KEPT as u64 + 10) {
        let oid = format!("o{n}");
        model
            .project(&on(
                LIBRARY_DOMAIN,
                n,
                vec![observed(false, &[(FILE, oid.as_str())])],
            ))
            .unwrap();
    }
    let oldest_kept = model.since(0)[0].at;
    assert!(model.gapped(0), "the first changes were dropped");
    assert!(model.gapped(oldest_kept - 2), "one dropped change is a gap");
    assert!(
        !model.gapped(oldest_kept - 1),
        "told up to the one before the oldest kept: nothing missed"
    );
    assert!(!model.gapped(model.last()));
}
