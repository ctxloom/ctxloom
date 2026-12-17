//! A tree's viewers through the kernel (`Harness`): opened and closed
//! idempotently and out of order, announced to exactly the viewers a change
//! touches, and snapshotted.

use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::Cover;
use angzarr_embedded::Registry;

use crate::{
    tree_viewers_root, Announce, Announced, Change, CloseView, OpenView, TreeViewersAggregate,
    TreeViewersCommand, TreeViewersEvent, ViewClosed, ViewOpened, Viewer, ViewerKey,
    TREE_VIEWERS_DOMAIN,
};

const TREE: &str = "projects/amber-quiet-heron/checkouts/calm-river-fox/library";

/// The tree-viewers aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::TreeViewers<TreeViewersAggregate>;

fn tree() -> Harness<Adapter> {
    let mut registry = Registry::new();
    crate::register_tree_viewers(&mut registry, TreeViewersAggregate::default).unwrap();
    let cover = Cover {
        aggregate: TREE_VIEWERS_DOMAIN.to_string(),
        root: Some(tree_viewers_root(TREE)),
        edition: None,
    };
    Harness::new(registry, cover).with_samples(Samples::starting_at(100))
}

fn viewer(session: &str, run: &str, paths: &[&str]) -> Viewer {
    Viewer {
        session: session.to_string(),
        run: run.to_string(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
        files: Vec::new(),
        bundles: Vec::new(),
        epoch: 0,
    }
}

fn key(session: &str, run: &str) -> ViewerKey {
    ViewerKey {
        session: session.to_string(),
        run: run.to_string(),
    }
}

fn open(v: Viewer) -> OpenView {
    OpenView {
        tree: TREE.to_string(),
        viewer: v,
    }
}

fn close(session: &str, run: &str) -> CloseView {
    CloseView {
        tree: TREE.to_string(),
        viewer: key(session, run),
    }
}

fn announce(seq: u64, paths: &[&str]) -> Announce {
    Announce {
        tree: TREE.to_string(),
        seq,
        changes: paths
            .iter()
            .map(|p| Change {
                path: p.to_string(),
                content_id: format!("cid-{p}"),
            })
            .collect(),
    }
}

fn run(
    harness: &mut Harness<Adapter>,
    command: impl Into<TreeViewersCommand>,
) -> Vec<TreeViewersEvent> {
    harness.when(command).result().expect("not refused")
}

/// Opening a view records it, and the folded state holds the viewer under
/// its `(session, run)` key.
#[test]
fn an_open_records_the_viewer_under_its_key() {
    let mut harness = tree();
    let events = run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    assert_eq!(
        events,
        vec![TreeViewersEvent::ViewOpened(ViewOpened {
            tree: TREE.to_string(),
            viewer: viewer("s1", "r1", &["a.md"]),
        })]
    );
    let state = harness.state().state().clone();
    assert_eq!(state.tree, TREE);
    assert_eq!(
        state.viewers.get(&("s1".to_string(), "r1".to_string())),
        Some(&viewer("s1", "r1", &["a.md"]))
    );
}

/// A re-delivered open of a present viewer with the same loadout records
/// nothing, however the paths were ordered or repeated.
#[test]
fn a_repeated_open_with_the_same_loadout_records_nothing() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md", "b.md"])));
    let again = run(
        &mut harness,
        open(viewer("s1", "r1", &["b.md", "a.md", "b.md"])),
    );
    assert_eq!(again, vec![]);
}

/// An open of a present viewer with another loadout replaces its paths.
#[test]
fn an_open_with_a_new_loadout_replaces_the_viewers_paths() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    let events = run(&mut harness, open(viewer("s1", "r1", &["c.md"])));
    assert_eq!(events.len(), 1);
    let state = harness.state().state().clone();
    assert_eq!(state.viewers.len(), 1);
    assert_eq!(
        state.viewers[&("s1".to_string(), "r1".to_string())],
        viewer("s1", "r1", &["c.md"])
    );
}

/// Closing a present viewer removes it.
#[test]
fn a_close_removes_the_present_viewer() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    let events = run(&mut harness, close("s1", "r1"));
    assert_eq!(
        events,
        vec![TreeViewersEvent::ViewClosed(ViewClosed {
            tree: TREE.to_string(),
            viewer: key("s1", "r1"),
        })]
    );
    assert!(harness.state().state().viewers.is_empty());
}

/// The `closed` set stays bounded (Q7): a close of a view that is present leaves nothing behind,
/// since its open has landed.
#[test]
fn a_close_of_a_present_view_leaves_no_closed_key() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    run(&mut harness, close("s1", "r1"));
    assert!(harness.state().state().closed.is_empty());
    assert!(harness.state().state().viewers.is_empty());
}

/// A close that arrives before its open is remembered, once: the same close again records
/// nothing while it is remembered.
#[test]
fn a_repeated_close_of_a_remembered_close_records_nothing() {
    let mut harness = tree();
    run(&mut harness, close("s1", "r1"));
    assert_eq!(run(&mut harness, close("s1", "r1")), vec![]);
    assert_eq!(harness.state().state().closed.len(), 1);
}

/// A close that arrives before its open is not refused, the open that follows it leaves no viewer,
/// and the close is dropped once that open has landed: the closed set holds nothing for a run
/// whose open and close have both arrived.
#[test]
fn an_out_of_order_close_then_open_leaves_no_viewer_and_no_closed_key() {
    let mut harness = tree();
    run(&mut harness, close("s1", "r1"));
    assert_eq!(harness.state().state().closed.len(), 1, "remembered");
    let opened = run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    assert_eq!(
        opened,
        vec![TreeViewersEvent::ViewClosed(ViewClosed {
            tree: TREE.to_string(),
            viewer: key("s1", "r1"),
        })],
        "the late open settles the remembered close"
    );
    assert!(harness.state().state().viewers.is_empty());
    assert!(
        harness.state().state().closed.is_empty(),
        "dropped once its open landed"
    );
    assert_eq!(
        run(&mut harness, announce(1, &["a.md"])),
        vec![],
        "and nobody is announced to"
    );
}

/// The closed set is bounded by the runs whose close is ahead of their open, however many runs
/// came and went on the tree.
#[test]
fn the_closed_set_does_not_grow_with_the_runs_that_came_and_went() {
    let mut harness = tree();
    for n in 0..50 {
        let run_id = format!("r{n}");
        run(&mut harness, open(viewer("s1", &run_id, &["a.md"])));
        run(&mut harness, close("s1", &run_id));
    }
    for n in 50..60 {
        let run_id = format!("r{n}");
        run(&mut harness, close("s1", &run_id));
        run(&mut harness, open(viewer("s1", &run_id, &["a.md"])));
    }
    assert!(harness.state().state().closed.is_empty());
    assert!(harness.state().state().viewers.is_empty());
}

/// Closing one run leaves another run of the same session viewing.
#[test]
fn a_close_leaves_the_sessions_other_runs_viewing() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    run(&mut harness, open(viewer("s1", "r2", &["a.md"])));
    run(&mut harness, close("s1", "r1"));
    let state = harness.state().state().clone();
    assert_eq!(state.viewers.len(), 1);
    assert!(state
        .viewers
        .contains_key(&("s1".to_string(), "r2".to_string())));
}

/// An announcement lists only the viewers that loaded a touched path, each
/// with its loadout, and carries the change.
#[test]
fn an_announcement_lists_only_the_viewers_it_touches() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md", "b.md"])));
    run(&mut harness, open(viewer("s2", "r1", &["c.md"])));
    let events = run(&mut harness, announce(7, &["b.md", "z.md"]));
    assert_eq!(
        events,
        vec![TreeViewersEvent::Announced(Announced {
            tree: TREE.to_string(),
            seq: 7,
            changes: announce(7, &["b.md", "z.md"]).changes,
            viewers: vec![viewer("s1", "r1", &["a.md", "b.md"])],
        })]
    );
}

/// An announcement no viewer's paths meet records nothing, and neither does
/// one on a tree nobody views.
#[test]
fn an_announcement_touching_no_viewer_records_nothing() {
    let mut harness = tree();
    assert_eq!(run(&mut harness, announce(1, &["a.md"])), vec![]);
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    assert_eq!(run(&mut harness, announce(2, &["other.md"])), vec![]);
}

/// A closed viewer is not announced to.
#[test]
fn an_announcement_skips_a_closed_viewer() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md"])));
    run(&mut harness, close("s1", "r1"));
    assert_eq!(run(&mut harness, announce(3, &["a.md"])), vec![]);
}

/// A snapshot restores to the same viewers and the same closed keys (a close ahead of its open),
/// and a restored close still ignores a late open.
#[test]
fn a_snapshot_round_trips_the_viewers_and_the_closed_keys() {
    let mut harness = tree();
    run(&mut harness, open(viewer("s1", "r1", &["a.md", "b.md"])));
    run(&mut harness, close("s2", "r9"));
    let aggregate = harness.state().clone();
    let anchor = crate::domain::TreeViewers::snapshot(&aggregate.0).expect("a snapshot");
    assert_eq!(anchor.tree, TREE);
    assert_eq!(anchor.viewers, vec![viewer("s1", "r1", &["a.md", "b.md"])]);
    assert_eq!(anchor.closed, vec![key("s2", "r9")]);

    let mut restored = TreeViewersAggregate::default();
    crate::domain::TreeViewers::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), aggregate.state());
}

/// A viewers stream's root is the UUIDv5 of the tree's name, and differs per
/// tree.
#[test]
fn a_trees_viewers_root_is_the_uuid_of_its_name_and_differs_per_tree() {
    assert_eq!(tree_viewers_root(TREE), tree_viewers_root(TREE));
    assert_ne!(
        tree_viewers_root(TREE),
        tree_viewers_root("users/me/library")
    );
    assert_eq!(
        tree_viewers_root(TREE),
        angzarr_embedded::v1::Uuid::from_bytes(*sessions::root_of(TREE).as_bytes())
    );
}

/// A viewer carries what its run's context holds (each loaded path's content
/// id, and the loadout's bundles), sorted; an open that differs only in an id
/// replaces the view, since the evidence changed, and an announcement hands
/// the evidence back with the viewer.
#[test]
fn a_viewer_carries_the_loadout_evidence_a_fan_out_needs() {
    let with = |id: &str, bundles: &[&str]| Viewer {
        files: vec![Change {
            path: "a.md".to_string(),
            content_id: id.to_string(),
        }],
        bundles: bundles.iter().map(|b| b.to_string()).collect(),
        ..viewer("s1", "r1", &["a.md"])
    };
    let mut harness = tree();
    run(&mut harness, open(with("old", &["z", "y", "z"])));
    assert_eq!(
        run(&mut harness, open(with("old", &["y", "z"]))),
        vec![],
        "the same evidence listed otherwise is no change"
    );
    let replaced = run(&mut harness, open(with("new", &["y", "z"])));
    assert_eq!(replaced.len(), 1, "a new content id replaces the view");
    let announced = run(&mut harness, announce(3, &["a.md"]));
    let [TreeViewersEvent::Announced(announced)] = announced.as_slice() else {
        panic!("one Announced: {announced:?}");
    };
    assert_eq!(announced.viewers, vec![with("new", &["y", "z"])]);
}

/// A file new to a bundle the viewer's loadout names reaches the viewer
/// though it loaded no such path; a file of another bundle does not.
#[test]
fn a_new_file_in_a_loaded_bundle_reaches_the_viewer() {
    let mut harness = tree();
    let mut bundled = viewer("s1", "r1", &["content/bundles/v2/demo/a.md"]);
    bundled.bundles = vec!["demo".to_string()];
    run(&mut harness, open(bundled));
    let other = run(
        &mut harness,
        announce(1, &["content/bundles/v2/other/new.md"]),
    );
    assert_eq!(other, vec![], "another bundle's file reaches no one");
    let fresh = run(
        &mut harness,
        announce(2, &["content/bundles/v2/demo/new.md"]),
    );
    let [TreeViewersEvent::Announced(announced)] = fresh.as_slice() else {
        panic!("one Announced: {fresh:?}");
    };
    assert_eq!(announced.viewers.len(), 1);
}

/// An open from an earlier epoch of a run than the view the tree holds is stale and records
/// nothing: a loadout recorded late does not put back what a later recording replaced. A later
/// epoch replaces the view, with the same paths or others.
#[test]
fn an_open_of_an_earlier_epoch_than_the_view_holds_is_ignored() {
    let mut harness = tree();
    let at = |epoch: u32, paths: &[&str]| Viewer {
        epoch,
        ..viewer("s1", "r1", paths)
    };
    run(&mut harness, open(at(2, &["new.md"])));
    let stale = run(&mut harness, open(at(1, &["old.md"])));
    assert_eq!(stale, vec![], "an earlier epoch changes nothing");
    let held = harness.state().state().clone();
    assert_eq!(
        held.viewers[&("s1".to_string(), "r1".to_string())].paths,
        ["new.md"]
    );
    let later = run(&mut harness, open(at(3, &["newer.md"])));
    assert_eq!(later.len(), 1, "a later epoch replaces the view");
}
