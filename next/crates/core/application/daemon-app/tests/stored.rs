//! The daemon's store as the program before the move to angzarr 878a546 wrote it, read by the program after it. The file was written
//! by `mvp` at 9dc54160b (angzarr aee34fbc) in the acceptance scenario RUN-PLACE-002, checkpointed to one file: the stream of a worker
//! (`worker`) and the scheduler's.

use std::path::Path;

use angzarr_embedded::angzarr_router::page_event;
use angzarr_embedded::Payload as _;
use angzarr_ports::{EventStore as _, ReadStore as _, ReadUnit as _, StreamRef};
use angzarr_store_sqlite::connect::{self, Settings};
use angzarr_store_sqlite::SqliteStore;
use file_system::{Fs as _, Perms};
use test_dir::TestDir;
use uuid::Uuid;
use worker::domain::WorkerEvent;

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new(os::host().flavor().top())).expect("a file system")
}

fn angzarr_fs() -> angzarr_embedded_host::file_system::Os {
    angzarr_embedded_host::file_system::Os::new(
        angzarr_embedded_host::os::host(),
        Path::new(angzarr_embedded_host::os::host().flavor().top()),
    )
    .expect("a file system")
}

/// The newest migration that the file's ledger holds, looked at without opening the store.
async fn newest(file: &Path) -> u64 {
    connect::ledger_at(&angzarr_fs(), file, &Settings::default())
        .await
        .expect("a ledger")
        .expect("a file")
        .iter()
        .map(|m| m.version)
        .max()
        .expect("a migration")
}

/// The newest migration of this build.
fn newest_of_build() -> u64 {
    SqliteStore::build_migrations()
        .iter()
        .map(|m| m.version)
        .max()
        .expect("a migration")
}

/// Every event of every worker that the old program recorded is opened by the new store and decoded by the new domain.
#[tokio::test]
async fn the_worker_stream_written_before_the_move_opens_and_decodes_after_it() {
    let dir = TestDir::new("daemon-stored");
    let file = dir.path().join("store.db");
    let kept =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mvp-9dc54160b-daemon-store.db");
    let bytes = fs().read(&kept).expect("the fixture");
    fs().write_atomic(&file, &bytes, Perms::Exact(os::Mode::PRIVATE_FILE))
        .expect("a copy of the fixture");
    let connections = connect::to_write(&file, &Settings::default())
        .await
        .expect("the store of the program before the move opens");
    let store = SqliteStore::over(connections);
    let covers = store
        .begin_read()
        .await
        .expect("a read")
        .covers("worker")
        .await
        .expect("the workers");
    assert!(!covers.is_empty(), "the fixture has a worker");
    let mut decoded = 0;
    for cover in covers {
        let root = Uuid::try_from(cover.root.as_ref().expect("a root")).expect("a uuid");
        let slice = store
            .read(StreamRef::main("worker", root), 0, None)
            .await
            .expect("the stream");
        for page in &slice.pages {
            let any = page_event(page).expect("an event");
            WorkerEvent::from_any(any).expect("an event of the worker that the new domain decodes");
            decoded += 1;
        }
    }
    assert_eq!(decoded, 18);
}

/// The daemon's store of the build before the move to angzarr aa12756 has the newest ledger of this build: the move brings no
/// migration to a store, and the workers in it decode.
#[tokio::test]
async fn the_store_of_the_build_before_the_move_needs_no_migration_and_decodes() {
    let dir = TestDir::new("daemon-stored-same-ledger");
    let file = dir.path().join("store.db");
    let kept =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mvp-88e9f4055-daemon-store.db");
    let bytes = fs().read(&kept).expect("the fixture");
    fs().write_atomic(&file, &bytes, Perms::Exact(os::Mode::PRIVATE_FILE))
        .expect("a copy of the fixture");
    assert_eq!(newest(&file).await, newest_of_build());
    let connections = connect::to_write(&file, &Settings::default())
        .await
        .expect("the store of the build before the move opens");
    let store = SqliteStore::over(connections);
    let covers = store
        .begin_read()
        .await
        .expect("a read")
        .covers("worker")
        .await
        .expect("the workers");
    let mut decoded = 0;
    for cover in covers {
        let root = Uuid::try_from(cover.root.as_ref().expect("a root")).expect("a uuid");
        let slice = store
            .read(StreamRef::main("worker", root), 0, None)
            .await
            .expect("the stream");
        for page in &slice.pages {
            WorkerEvent::from_any(page_event(page).expect("an event")).expect("decodes");
            decoded += 1;
        }
    }
    assert_eq!(decoded, 26);
    assert_eq!(
        newest(&file).await,
        newest_of_build(),
        "opening migrated nothing"
    );
}
