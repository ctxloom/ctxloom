//! The daemon's store as the build 4f3deac18 (the first that says "worker") wrote it, read by this one. The file was written by that
//! build in the acceptance scenario RUN-PLACE-002, checkpointed to one file: the stream of a worker (`worker`) and the scheduler's.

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

/// The daemon's store of the build 4f3deac18 (the first that says "worker") has an older ledger than this build's (the outbox came
/// between): the open that writes migrates it, once, and the workers in it decode.
#[tokio::test]
async fn the_store_of_the_earlier_build_is_migrated_at_open_and_decodes() {
    let dir = TestDir::new("daemon-stored-same-ledger");
    let file = dir.path().join("store.db");
    let kept = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/worker-4f3deac18-daemon-store.db");
    let bytes = fs().read(&kept).expect("the fixture");
    fs().write_atomic(&file, &bytes, Perms::Exact(os::Mode::PRIVATE_FILE))
        .expect("a copy of the fixture");
    assert!(
        newest(&file).await < newest_of_build(),
        "the outbox's migration came between"
    );
    let connections = connect::to_write(&file, &Settings::default())
        .await
        .expect("the store of the earlier build opens");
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
        "the open brought the ledger forward"
    );
}
