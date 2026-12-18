//! The positions of the trees a checkouts projection holds.

use std::sync::Arc;

use run_launcher::fakes::TestEdge;
use run_ports::Edge;

use super::Snapshot;

const TREE: &str = "projects/p/checkouts/c/library";

fn tree_name() -> library_tree::TreeName {
    library_tree::TreeName::parse_checkout(TREE).expect("a checkout's tree")
}

/// An outside change of `path` to `oid` recorded on [`TREE`] (a scan that finds every file the
/// record holds, `path` at `oid`), against `base`.
async fn observe(edge: &TestEdge, base: &str, path: &str, oid: &str) {
    let mut checkouts = library_checkout::caught_up(library_checkout::LibraryCheckouts::default());
    checkouts.step(&edge.store, edge.catalog()).await.unwrap();
    let mut listing = checkouts
        .projector()
        .checkouts()
        .tree(&tree_name().root())
        .map(library_tree::Library::listed)
        .unwrap_or_default();
    listing.insert(path.to_string(), oid.to_string());
    let fact = library_tree::RecordTreeListed {
        name: TREE.to_string(),
        base_cause: base.to_string(),
        files: listing
            .into_iter()
            .map(|(path, oid)| library_tree::DirtyPath { path, oid })
            .collect(),
    };
    edge.record(library_tree::listing_book(&tree_name(), &fact))
        .await
        .unwrap();
}

async fn last_cause(edge: &TestEdge) -> String {
    let mut checkouts = library_checkout::caught_up(library_checkout::LibraryCheckouts::default());
    checkouts.step(&edge.store, edge.catalog()).await.unwrap();
    let held = checkouts.projector().checkouts();
    held.tree(&tree_name().root())
        .map(|tree| tree.last_cause.clone())
        .unwrap_or_default()
}

/// A loadout's files: each wanted tree, and in it each file a bundle of the
/// loadout (or the config) draws on, at the content id the record holds now;
/// a file of no bundle of it, a file gone and a tree not wanted are left out.
#[tokio::test]
async fn a_loadouts_files_are_the_drawn_on_files_at_their_ids() {
    const DEMO: &str = "content/bundles/v2/demo/fragments/a.md";
    const OTHER: &str = "content/bundles/v2/other/fragments/b.md";
    let edge = Arc::new(TestEdge::new());
    observe(&edge, "", "config.yaml", "o0").await;
    observe(&edge, &last_cause(&edge).await, DEMO, "o1").await;
    observe(&edge, &last_cause(&edge).await, OTHER, "o2").await;
    observe(&edge, &last_cause(&edge).await, "config.yaml", "o3").await;
    let mut checkouts = library_checkout::caught_up(library_checkout::LibraryCheckouts::default());
    checkouts.step(&edge.store, edge.catalog()).await.unwrap();
    let held = checkouts.projector().checkouts();
    let plan = runs::Loadout {
        agent: "a".to_string(),
        bundles: vec!["demo".to_string()],
        ..runs::Loadout::default()
    };
    let loaded = Snapshot::of(&held, |tree| tree == TREE).loaded(plan.clone());
    assert_eq!(loaded.trees, [TREE]);
    assert_eq!(loaded.agent, "a", "the plan's own names are kept");
    let ids: Vec<(&str, &str)> = loaded
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.content_id.as_str()))
        .collect();
    assert_eq!(ids, [("config.yaml", "o3"), (DEMO, "o1")]);
    let none = Snapshot::of(&held, |_| false).loaded(plan);
    assert!(none.trees.is_empty() && none.files.is_empty());
}
