//! The daemon's store as the program before the move to angzarr 878a546 wrote it, read by the program after it. The file was written
//! by `mvp` at 9dc54160b (angzarr aee34fbc) in the acceptance scenario RUN-PLACE-002, checkpointed to one file: the stream of a seat
//! (`seat`) and the scheduler's.

use std::path::Path;

use angzarr_embedded::angzarr_router::page_event;
use angzarr_embedded::Payload as _;
use angzarr_ports::{EventStore as _, ReadStore as _, ReadUnit as _, StreamRef};
use angzarr_store_sqlite::connect::{self, Settings};
use angzarr_store_sqlite::SqliteStore;
use file_system::{Fs as _, Perms};
use seat::domain::SeatEvent;
use test_dir::TestDir;
use uuid::Uuid;

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new(os::host().flavor().top())).expect("a file system")
}

/// Every event of every seat that the old program recorded is opened by the new store and decoded by the new domain.
#[tokio::test]
async fn the_seat_stream_written_before_the_move_opens_and_decodes_after_it() {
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
        .covers("seat")
        .await
        .expect("the seats");
    assert!(!covers.is_empty(), "the fixture has a seat");
    let mut decoded = 0;
    for cover in covers {
        let root = Uuid::try_from(cover.root.as_ref().expect("a root")).expect("a uuid");
        let slice = store
            .read(StreamRef::main("seat", root), 0, None)
            .await
            .expect("the stream");
        for page in &slice.pages {
            let any = page_event(page).expect("an event");
            SeatEvent::from_any(any).expect("an event of the seat that the new domain decodes");
            decoded += 1;
        }
    }
    assert_eq!(decoded, 18);
}
