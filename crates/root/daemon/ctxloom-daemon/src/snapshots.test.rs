//! The purge of snapshots for a build, over an in-memory store and a
//! temporary home's daemon files.

use angzarr_embedded::angzarr_proto::v1::{Cover, Snapshot};
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, SnapshotStore, StreamRef};
use ctxloom_compose::daemon::files::DaemonFiles;

use super::snapshots_for_this_build;
use ctxloom_compose::fixtures;

const OLD: &str = "v0.7.0-aaaaaaa-20261201T000000";
const NEW: &str = "v0.7.0-bbbbbbb-20261207T000000";

fn cover(n: u8) -> Cover {
    Cover {
        aggregate: "sessions".to_string(),
        root: Some(Uuid::from_bytes([n; 16])),
        edition: None,
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        sequence: Some(angzarr_embedded::v1::Sequence::at(3)),
        state: Some(Any {
            type_url: "/t.v1.State".to_string(),
            value: vec![1].into(),
        }),
        rules_version: "0.7.0".to_string(),
    }
}

/// A store holding a snapshot of two streams, and the files of a fresh home.
async fn stored() -> (SqliteStore, DaemonFiles, file_system::Rooted) {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    let store = SqliteStore::over(
        angzarr_embedded::angzarr_store_sqlite::connect::in_memory(&Default::default())
            .await
            .unwrap(),
    );
    for n in [1, 2] {
        let cover = cover(n);
        let stream = StreamRef::try_from(&cover).unwrap();
        store.write_snapshot(stream, &snapshot()).await.unwrap();
    }
    (store, files, root)
}

async fn held(store: &SqliteStore, n: u8) -> bool {
    let cover = cover(n);
    let stream = StreamRef::try_from(&cover).unwrap();
    store.read_snapshot(stream).await.unwrap().is_some()
}

/// A home no build has purged for loses every snapshot and records the build, so the next start of
/// that build removes none.
#[tokio::test]
async fn a_home_with_no_recorded_build_is_purged_and_the_build_recorded() {
    let (store, files, _root) = stored().await;
    assert_eq!(
        snapshots_for_this_build(&store, &files, NEW).await.unwrap(),
        Some(2)
    );
    assert!(!held(&store, 1).await && !held(&store, 2).await);
    assert_eq!(files.snapshot_build().as_deref(), Some(NEW));
}

/// A different build folds otherwise, so its predecessor's snapshots go and it takes the record.
#[tokio::test]
async fn another_build_than_the_recorded_one_purges_and_rewrites_the_record() {
    let (store, files, _root) = stored().await;
    files.record_snapshot_build(OLD).unwrap();
    assert_eq!(
        snapshots_for_this_build(&store, &files, NEW).await.unwrap(),
        Some(2)
    );
    assert!(!held(&store, 1).await);
    assert_eq!(files.snapshot_build().as_deref(), Some(NEW));
}

/// The same build restarting keeps its snapshots; purging them at every start would replay every
/// stream whole after each restart.
#[tokio::test]
async fn the_recorded_build_leaves_its_snapshots_and_its_record_alone() {
    let (store, files, _root) = stored().await;
    files.record_snapshot_build(NEW).unwrap();
    assert_eq!(
        snapshots_for_this_build(&store, &files, NEW).await.unwrap(),
        None
    );
    assert!(held(&store, 1).await && held(&store, 2).await);
    assert_eq!(files.snapshot_build().as_deref(), Some(NEW));
}

/// A purge whose build cannot be recorded fails the start, since serving on would silently purge
/// again every start.
#[tokio::test]
async fn a_build_that_cannot_be_recorded_fails_the_start() {
    let (store, _files, root) = stored().await;
    // The daemon directory's place is a file: nothing can be recorded there.
    let home = root.root().join("blocked");
    fixtures::put_mode(&home, "a file where a directory goes", 0o644);
    let files = DaemonFiles::new(fixtures::fs(), &home);
    let failed = snapshots_for_this_build(&store, &files, NEW)
        .await
        .unwrap_err();
    assert!(
        matches!(failed, super::PurgeFailed::Unrecorded(_)),
        "{failed}"
    );
}
