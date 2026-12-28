//! A record that the program before the move to angzarr 878a546 wrote, read by the program after it. The files were written by `mvp`
//! at 9dc54160b (angzarr aee34fbc), by the scenario RUN-PLACE-002 of the acceptance suite: a child's run store (`run`) and the daemon's
//! store (`seat`, `scheduler`), each checkpointed to one file.

use std::path::{Path, PathBuf};

use file_system::{Fs as _, Perms};
use run_records::FileRunRecords;
use seat_ports::{RunRecords as _, SeatName};
use test_dir::TestDir;

fn copy_of(fixture: &str, dir: &TestDir) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(fixture);
    let to = dir.path().join("run.db");
    let fs = file_system::Os::new(os::host(), Path::new(os::host().flavor().top()))
        .expect("a file system");
    let bytes = fs.read(&from).expect("the fixture");
    fs.write_atomic(&to, &bytes, Perms::Exact(os::Mode::PRIVATE_FILE))
        .expect("a copy of the fixture");
    to
}

/// What the old program recorded for a run is read by the new one, whole, in order.
#[tokio::test]
async fn a_run_record_written_before_the_move_is_read_after_it() {
    let dir = TestDir::new("run-records-stored");
    let file = copy_of("mvp-9dc54160b-run.db", &dir);
    let records = FileRunRecords::new(Box::new(move |_, _| Some(file.clone())));
    let pages = records
        .pages(&SeatName::from("brisk-copper-moth"), "brisk-copper-moth.1")
        .await
        .expect("a record written by the program before the move is read");
    assert_eq!(pages.expect("a record").len(), 5);
}
