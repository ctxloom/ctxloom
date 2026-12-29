//! A record that the program before the move to angzarr 878a546 wrote, read by the program after it. The files `mvp-9dc54160b-*` were written by `mvp`
//! at 9dc54160b (angzarr aee34fbc), by the scenario RUN-PLACE-002 of the acceptance suite: a child's run store (`run`) and the daemon's
//! store (`worker`, `scheduler`), each checkpointed to one file.

use std::path::{Path, PathBuf};

use file_system::{Fs as _, Perms};
use run_records::FileRunRecords;
use test_dir::TestDir;
use worker_ports::{Record, RunRecords as _, Runner, WorkerName};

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
        .pages(
            &WorkerName::from("brisk-copper-moth"),
            "brisk-copper-moth.1",
            Runner::Gone,
        )
        .await
        .expect("a record written by the program before the move is read");
    assert!(
        matches!(pages, Record::Pages(ref p) if p.len() == 5),
        "{pages:?}"
    );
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
    angzarr_store_sqlite::connect::ledger_at(
        &angzarr_fs(),
        file,
        &angzarr_store_sqlite::connect::Settings::default(),
    )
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
    angzarr_store_sqlite::SqliteStore::build_migrations()
        .iter()
        .map(|m| m.version)
        .max()
        .expect("a migration")
}

/// A runner that lives has its record open, in the form of the build it runs, which is older. The daemon reads: the record is not
/// brought forward (its ledger is what it was, and the runner is neither refused nor held up), and the read says it did not open it.
#[tokio::test]
async fn the_record_of_a_runner_that_lives_is_not_brought_forward_by_a_read() {
    use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
    use angzarr_store_sqlite::sqlx::{self, Connection as _};

    let dir = TestDir::new("run-records-lives-older");
    let file = copy_of("mvp-9dc54160b-run.db", &dir);
    let before = newest(&file).await;
    assert!(
        before < newest_of_build(),
        "the fixture is older than the build"
    );
    // The living runner: a writer that holds the record open, and a transaction of its own.
    let mut writer = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&file)
            .busy_timeout(std::time::Duration::ZERO),
    )
    .await
    .expect("the runner's connection");
    let mut turn = writer.begin().await.expect("a transaction");
    let copy = |n: i64| {
        sqlx::query(
            "INSERT INTO events (domain, edition, root, sequence, command_id, page, wire) SELECT domain, edition, root, ?, command_id, page, wire FROM events WHERE sequence = 0",
        )
        .bind(n)
    };
    copy(5).execute(&mut *turn).await.expect("a page");
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = records
        .pages(
            &WorkerName::from("brisk-copper-moth"),
            "brisk-copper-moth.1",
            Runner::Lives,
        )
        .await
        .expect("a look that fails nothing");
    assert_eq!(read, Record::Behind);
    assert_eq!(newest(&file).await, before, "the ledger is what it was");
    copy(6)
        .execute(&mut *turn)
        .await
        .expect("the runner goes on writing");
    turn.commit().await.expect("and commits");
    assert_eq!(newest(&file).await, before);
    writer.close().await.expect("closed");
}

/// Of a runner that is gone the same record is brought forward by the read, and read.
#[tokio::test]
async fn the_record_of_a_runner_that_is_gone_is_brought_forward_and_read() {
    let dir = TestDir::new("run-records-gone-older");
    let file = copy_of("mvp-9dc54160b-run.db", &dir);
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = records
        .pages(
            &WorkerName::from("brisk-copper-moth"),
            "brisk-copper-moth.1",
            Runner::Gone,
        )
        .await
        .expect("read");
    assert!(
        matches!(read, Record::Pages(ref p) if p.len() == 5),
        "{read:?}"
    );
    assert_eq!(newest(&file).await, newest_of_build());
}

/// The next runner of the worker opens the record for writing at the moment that the daemon reads the record of the runner that is gone:
/// angzarr's migrators take turns, so both succeed, the record is brought forward once, and the pages are all there. Forced, not
/// waited for: both are started together, again and again, each time on a fresh copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_and_the_next_runners_open_at_once_each_succeed_and_the_record_is_whole() {
    use angzarr_store_sqlite::connect::{to_write, Settings};
    for round in 0..8 {
        let dir = TestDir::new(&format!("run-records-two-openings-{round}"));
        let file = copy_of("mvp-9dc54160b-run.db", &dir);
        let at = file.clone();
        let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
        let settings = Settings::default();
        let (read, opened) = tokio::join!(
            records.pages(
                &WorkerName::from("brisk-copper-moth"),
                "brisk-copper-moth.1",
                Runner::Gone
            ),
            to_write(&file, &settings),
        );
        let opened = opened.expect("the next runner opens the record");
        let read = read.expect("the daemon reads it");
        assert!(
            matches!(read, Record::Pages(ref p) if p.len() == 5),
            "{read:?}"
        );
        opened.close().await;
        assert_eq!(newest(&file).await, newest_of_build());
        let again = records
            .pages(
                &WorkerName::from("brisk-copper-moth"),
                "brisk-copper-moth.1",
                Runner::Gone,
            )
            .await
            .expect("read again");
        assert_eq!(read, again);
    }
}

/// The record of the build 4f3deac18 (the first that says "worker") is read by this one, whole and in order. Its ledger is older than
/// this build's (the outbox came between, and angzarr migrates at an OPEN), so the read of a runner that is gone brings it forward, once.
#[tokio::test]
async fn a_run_record_of_the_earlier_build_is_migrated_by_the_read_and_read() {
    let dir = TestDir::new("run-records-same-ledger");
    let file = copy_of("worker-4f3deac18-run.db", &dir);
    let before = newest(&file).await;
    assert!(
        before < newest_of_build(),
        "the outbox's migration came between"
    );
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = records
        .pages(
            &WorkerName::from("brisk-copper-moth"),
            "brisk-copper-moth.1",
            Runner::Gone,
        )
        .await
        .expect("read");
    assert!(
        matches!(read, Record::Pages(ref p) if p.len() == 13),
        "the record is whole"
    );
    assert_eq!(
        newest(&file).await,
        newest_of_build(),
        "the read migrated it"
    );
}
