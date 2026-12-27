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
