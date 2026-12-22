//! The loadout a run records: path → content id with the trees it was read
//! from, re-recorded within the run when its context is replaced.

use crate::aggregate::tests::Run;
use crate::{LoadedFile, Loadout, RecordLoadout, RunEvent};

fn file(tree: &str, path: &str, id: &str) -> LoadedFile {
    LoadedFile {
        tree: tree.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    }
}

fn loadout(files: Vec<LoadedFile>) -> Loadout {
    Loadout {
        trees: vec!["projects/p/checkouts/c/library".to_string()],
        bundles: vec!["alpha".to_string()],
        files,
        agent: String::new(),
        profiles: Vec::new(),
    }
}

fn record(epoch: u32, files: Vec<LoadedFile>) -> RecordLoadout {
    RecordLoadout {
        epoch,
        loadout: loadout(files),
    }
}

/// A run records the loadout it was planned with, and its state holds it.
#[test]
fn test_enqueued_run_records_its_loadout() {
    let mut run = Run::enqueued();
    let events = run.fact(
        record(0, vec![file("t", "content/bundles/v2/alpha/a.md", "id-a")]),
        "loadout:r:0",
    );
    assert!(
        matches!(events.as_slice(), [RunEvent::LoadoutRecorded(_)]),
        "{events:?}"
    );
    let held = run.state().loadout.expect("the loadout is held");
    assert_eq!(held.files[0].content_id, "id-a");
    assert_eq!(held.bundles, ["alpha"]);
    assert_eq!(run.state().loadout_epoch, 0);
}

/// A clear or a compaction re-records the loadout within the same run: the
/// later recording replaces the earlier, at its epoch.
#[test]
fn test_rerecord_within_the_run_replaces_the_loadout() {
    let mut run = Run::enqueued();
    run.fact(
        record(0, vec![file("t", "content/bundles/v2/alpha/a.md", "id-1")]),
        "loadout:r:0",
    );
    run.fact(
        record(1, vec![file("t", "content/bundles/v2/alpha/a.md", "id-2")]),
        "loadout:r:1",
    );
    let state = run.state();
    assert_eq!(state.loadout.expect("held").files[0].content_id, "id-2");
    assert_eq!(state.loadout_epoch, 1);
}

/// The same recording sent again under its key is a duplicate the kernel
/// answers; a recording of an epoch the run is past is ignored by the fold.
#[test]
fn test_stale_epoch_does_not_replace_a_newer_loadout() {
    let mut run = Run::enqueued();
    run.fact(
        record(2, vec![file("t", "content/bundles/v2/alpha/a.md", "new")]),
        "loadout:r:2",
    );
    run.fact(
        record(1, vec![file("t", "content/bundles/v2/alpha/a.md", "old")]),
        "loadout:r:1",
    );
    assert_eq!(
        run.state().loadout.expect("held").files[0].content_id,
        "new"
    );
}

/// A run that was never enqueued, or has ended, records no loadout.
#[test]
fn test_no_loadout_is_recorded_before_the_enqueue_or_after_the_end() {
    let mut fresh = Run::new();
    fresh.bug(record(0, Vec::new()), "loadout:r:0");
    let mut run = Run::enqueued();
    run.fact(
        crate::RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.fact(record(0, Vec::new()), "loadout:r:0").is_empty());
}

/// The loadout survives a snapshot round trip.
#[test]
fn test_loadout_survives_the_snapshot_anchor() {
    let mut run = Run::enqueued();
    run.fact(
        record(3, vec![file("t", "content/bundles/v2/alpha/a.md", "id-a")]),
        "loadout:r:3",
    );
    let state = run.state();
    let back = crate::aggregate::state_of(crate::aggregate::anchor_of(&state));
    assert_eq!(back.loadout, state.loadout);
    assert_eq!(back.loadout_epoch, 3);
}

/// A run's end names every tree any loadout it recorded drew on, so a policy
/// can close the run's views without reading the run; a re-record that
/// dropped a tree does not forget it.
#[test]
fn test_run_end_names_every_tree_a_recorded_loadout_drew_on() {
    let mut run = Run::enqueued();
    let two = |trees: &[&str]| RecordLoadout {
        epoch: 0,
        loadout: Loadout {
            trees: trees.iter().map(|t| t.to_string()).collect(),
            bundles: Vec::new(),
            files: Vec::new(),
            agent: String::new(),
            profiles: Vec::new(),
        },
    };
    run.fact(two(&["t-b", "t-a"]), "loadout:r:0");
    run.fact(
        RecordLoadout {
            epoch: 1,
            ..two(&["t-c"])
        },
        "loadout:r:1",
    );
    let events = run.fact(
        crate::RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    let ended = events
        .iter()
        .find_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("a RunEnded");
    assert_eq!(ended.viewed_trees, ["t-a", "t-b", "t-c"]);
}
