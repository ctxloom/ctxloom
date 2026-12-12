//! The tree-announce policy: what an event announces, and a library tree's
//! change reaching a viewer end to end.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{
    command_page, event_page, CommandBook, CommandPage, Cover, Fact, FactOrigin,
};
use angzarr_embedded::{
    Any, CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef,
};
use library_tree::{
    tree_root, Change as TreeChange, ChangeStatus, LibraryAggregate, LibraryEvent,
    RecordTreeObserved, TreeKind, LIBRARY_DOMAIN,
};
use tree_viewers::{
    tree_viewers_root, Change, OpenView, TreeViewersAggregate, TreeViewersCommand,
    TreeViewersEvent, Viewer, TREE_VIEWERS_DOMAIN,
};

const TREE: &str = "projects/p/checkouts/c/library";
const FILE: &str = "content/bundles/v2/demo/a.md";

fn observed(changes: Vec<TreeChange>) -> LibraryEvent {
    LibraryEvent::TreeObserved(library_tree::TreeObserved {
        name: TREE.to_string(),
        changes,
        ..library_tree::TreeObserved::default()
    })
}

fn modified(path: &str, to: &str) -> TreeChange {
    TreeChange {
        path: path.to_string(),
        status: ChangeStatus::Modified,
        from_oid: "old".to_string(),
        to_oid: to.to_string(),
        from_path: String::new(),
    }
}

/// An observation announces its changed paths with their content ids, at the
/// sequence of the event that recorded them.
#[test]
fn test_observation_announces_its_paths_and_ids_at_its_sequence() {
    let announce =
        super::announce_of(&observed(vec![modified(FILE, "new")]), 7).expect("announces");
    assert_eq!(announce.tree, TREE);
    assert_eq!(announce.seq, 7);
    assert_eq!(
        announce.changes,
        vec![Change {
            path: FILE.to_string(),
            content_id: "new".to_string()
        }]
    );
}

/// An observation that changed no path, and an event of another kind,
/// announce nothing.
#[test]
fn test_events_that_change_no_path_announce_nothing() {
    assert!(super::announce_of(&observed(Vec::new()), 1).is_none());
    let failed = LibraryEvent::ChangeFailed(library_tree::ChangeFailed::default());
    assert!(super::announce_of(&failed, 1).is_none());
}

fn library_cover() -> Cover {
    Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(TREE)),
        edition: None,
    }
}

fn viewers_cover() -> Cover {
    Cover {
        domain: TREE_VIEWERS_DOMAIN.to_string(),
        root: Some(tree_viewers_root(TREE)),
        edition: None,
    }
}

fn observation(
    base_cause: &str,
    head: &str,
    changes: Vec<TreeChange>,
    baseline: bool,
) -> RecordTreeObserved {
    RecordTreeObserved {
        name: TREE.to_string(),
        kind: TreeKind::Checkout,
        base_cause: base_cause.to_string(),
        head_before: "h-0".to_string(),
        head_after: head.to_string(),
        tree_after: format!("tree-of-{head}"),
        changes,
        dirty_after: Default::default(),
        baseline,
    }
}

/// A change recorded on the library tree reaches the viewers of that tree: the
/// viewer that loaded the path is announced with the changed ids.
#[test]
fn test_library_change_is_announced_to_a_viewer_of_the_tree() {
    let mut registry = Registry::new();
    registry
        .aggregate::<LibraryAggregate>(LibraryAggregate::default)
        .unwrap()
        .aggregate::<TreeViewersAggregate>(TreeViewersAggregate::default)
        .unwrap();
    super::register(&mut registry);
    let store = MemoryStore::new();
    let mut samples = Samples::starting_at(100);
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    let kernel = Kernel::new(&registry).on_retryable(OnRetryable {
        max_retries: 0,
        ..OnRetryable::default()
    });

    let open = OpenView {
        tree: TREE.to_string(),
        viewer: Viewer {
            session: "s1".to_string(),
            run: "r1".to_string(),
            paths: vec![FILE.to_string()],
            files: Vec::new(),
            bundles: vec!["demo".to_string()],
            epoch: 0,
        },
    };
    let sampled = samples.next_sample();
    ready(kernel.handle::<TreeViewersAggregate, _>(
        &store,
        CommandBook::command_of(viewers_cover(), &TreeViewersCommand::from(open)),
        &sampled,
    ))
    .unwrap_or_else(|failure| panic!("{failure:?}"));

    let fact = |fact: RecordTreeObserved, key: &str| CommandBook {
        cover: Some(library_cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                origin: Some(FactOrigin {
                    external_id: key.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    };
    for (book, key) in [
        (fact(observation("", "h-0", Vec::new(), true), "k0"), "k0"),
        (
            fact(
                observation("k0", "h-1", vec![modified(FILE, "new")], false),
                "k1",
            ),
            "k1",
        ),
    ] {
        let _ = key;
        let sampled = samples.next_sample();
        ready(kernel.handle::<LibraryAggregate, _>(&store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    let cover = viewers_cover();
    let stream = StreamRef::try_from(&cover).unwrap();
    let announced: Vec<_> = ready(angzarr_embedded::EventStore::read(&store, stream, 0, None))
        .unwrap()
        .pages
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(event)) => {
                match TreeViewersEvent::from_any(event).unwrap() {
                    TreeViewersEvent::Announced(announced) => Some(announced),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(announced.len(), 1, "{announced:?}");
    assert_eq!(announced[0].changes[0].content_id, "new");
    assert_eq!(announced[0].viewers[0].run, "r1");
}
