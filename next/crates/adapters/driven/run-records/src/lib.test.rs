use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(
        file_system::Os::new(os::host(), std::path::Path::new(os::host().flavor().top()))
            .expect("a file system"),
    )
}

async fn made(file: &std::path::Path, pages: &[&[u8]]) {
    let options = SqliteConnectOptions::new()
        .filename(file)
        .create_if_missing(true);
    let mut conn = sqlx::SqliteConnection::connect_with(&options)
        .await
        .expect("a file");
    sqlx::query("CREATE TABLE events (domain TEXT NOT NULL, edition TEXT NOT NULL, root BLOB NOT NULL, sequence INTEGER NOT NULL, command_id BLOB, page BLOB NOT NULL, PRIMARY KEY (domain, edition, root, sequence))")
        .execute(&mut conn)
        .await
        .expect("a table");
    for (n, page) in pages.iter().enumerate() {
        sqlx::query("INSERT INTO events (domain, edition, root, sequence, page) VALUES ('run', '', x'00', ?, ?)")
            .bind(n as i64)
            .bind(*page)
            .execute(&mut conn)
            .await
            .expect("a row");
    }
    conn.close().await.expect("closed");
}

/// What a runner recorded is read back in order, whole; and the reading changes nothing of the file.
#[tokio::test]
async fn a_record_is_read_in_order_and_left_as_it_was() {
    let dir = TestDir::new("run-records");
    let file = dir.path().join("run.db");
    made(&file, &[b"first", b"second", b"third"]).await;
    let before = fs().read(&file).expect("bytes");
    let at = file.clone();
    let records = FileRunRecords::new(fs(), Box::new(move |_, _| Some(at.clone())));
    let pages = records
        .pages(&SeatName::from("s"), "s.1")
        .await
        .expect("read")
        .expect("a record");
    assert_eq!(
        pages,
        vec![b"first".to_vec(), b"second".to_vec(), b"third".to_vec()]
    );
    assert_eq!(fs().read(&file).expect("bytes"), before);
}

/// A run with no record file has no record: not an error.
#[tokio::test]
async fn a_run_without_a_file_has_no_record() {
    let records = FileRunRecords::new(fs(), Box::new(|_, _| None));
    assert_eq!(records.pages(&SeatName::from("s"), "s.1").await, Ok(None));
    let records = FileRunRecords::new(fs(), Box::new(|_, _| Some("/nonexistent/run.db".into())));
    assert_eq!(records.pages(&SeatName::from("s"), "s.1").await, Ok(None));
}

/// A record that a runner holds and writes to is read as it stands: the pages of the transactions that ended, whole, and nothing of one
/// that is open; and the writer is neither refused nor held up by the read (its busy wait is none here, so any wait is a refusal).
#[tokio::test]
async fn a_record_read_while_a_writer_has_a_transaction_open_shows_whole_turns_or_none() {
    let dir = TestDir::new("run-records-live");
    let file = dir.path().join("run.db");
    let mut writer = angzarr_store_sqlite::sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&file)
            .create_if_missing(true)
            .journal_mode(angzarr_store_sqlite::sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::ZERO),
    )
    .await
    .expect("a file");
    sqlx::query("CREATE TABLE events (domain TEXT NOT NULL, edition TEXT NOT NULL, root BLOB NOT NULL, sequence INTEGER NOT NULL, command_id BLOB, page BLOB NOT NULL, PRIMARY KEY (domain, edition, root, sequence))")
        .execute(&mut writer)
        .await
        .expect("a table");
    let insert = |n: i64, page: &'static [u8]| {
        sqlx::query("INSERT INTO events (domain, edition, root, sequence, page) VALUES ('run', '', x'00', ?, ?)")
            .bind(n)
            .bind(page)
    };
    let at = file.clone();
    let records = FileRunRecords::new(fs(), Box::new(move |_, _| Some(at.clone())));
    let read = || async {
        records
            .pages(&SeatName::from("s"), "s.1")
            .await
            .expect("read")
            .expect("a record")
    };
    // A turn that ended.
    let mut turn = sqlx::Connection::begin(&mut writer).await.expect("begin");
    insert(0, b"one-a").execute(&mut *turn).await.expect("row");
    insert(1, b"one-b").execute(&mut *turn).await.expect("row");
    turn.commit().await.expect("commit");
    // A turn that is open: its first page is written, the reader comes, then its second.
    let mut turn = sqlx::Connection::begin(&mut writer).await.expect("begin");
    insert(2, b"two-a").execute(&mut *turn).await.expect("row");
    assert_eq!(read().await, vec![b"one-a".to_vec(), b"one-b".to_vec()]);
    insert(3, b"two-b")
        .execute(&mut *turn)
        .await
        .expect("the writer is not refused by a read");
    assert_eq!(read().await, vec![b"one-a".to_vec(), b"one-b".to_vec()]);
    turn.commit()
        .await
        .expect("the writer's commit is not refused by a read");
    assert_eq!(
        read().await,
        vec![
            b"one-a".to_vec(),
            b"one-b".to_vec(),
            b"two-a".to_vec(),
            b"two-b".to_vec()
        ]
    );
    writer.close().await.expect("closed");
}
