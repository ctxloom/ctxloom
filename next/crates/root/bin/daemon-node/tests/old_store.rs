//! A store that the daemon made with the angzarr of the old pin (`2649d59c`: migrations 0001 to 0027) and that the daemon opens with
//! the new one (`6666e464`: 0028 to 0031 more). The store is made up here, from the old pin's own migration files (`tests/old-store/`, the
//! bytes they shipped with) and one row of an event: nothing of a real store, and no program of the old pin.
//!
//! What it shows: the open migrates it and keeps what it held; and a store whose applied migration is not the one this build has is
//! refused with a code of angzarr's, and left as it was.

use std::path::Path;

use angzarr_store_sqlite::connect;
use angzarr_store_sqlite::sqlx::migrate::Migrator;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::{Connection as _, Row as _, SqliteConnection};
use test_dir::TestDir;

/// The made-up event: a stream of the session domain, and a page that holds nothing.
const ROOT: [u8; 16] = [7; 16];

#[expect(
    clippy::disallowed_methods,
    reason = "a test's store of its own, in its own directory, made with the migrations of the old pin"
)]
async fn old_store(file: &Path) {
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/old-store");
    let migrator = Migrator::new(migrations).await.expect("the old migrations");
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(file)
            .create_if_missing(true),
    )
    .await
    .expect("a file");
    migrator.run(&mut conn).await.expect("the old store");
    // What the old build did when it made the store, in Rust, after the migrations: its two backfills (the columns of the events' meta, the
    // wire stamp) were done once, and the stamp says the wire package V1, which the new build writes as well.
    angzarr_store_sqlite::sqlx::query("UPDATE backfills SET done = 1")
        .execute(&mut conn)
        .await
        .expect("the backfills");
    angzarr_store_sqlite::sqlx::query(
        "INSERT INTO wire_stamp (id, oldest, newest) VALUES (1, 1, 1)",
    )
    .execute(&mut conn)
    .await
    .expect("the stamp");
    angzarr_store_sqlite::sqlx::query(
        "INSERT INTO events (domain, edition, root, sequence, command_id, page, wire) VALUES ('session', '', ?, 0, NULL, x'', 1)",
    )
    .bind(ROOT.to_vec())
    .execute(&mut conn)
    .await
    .expect("an event");
    conn.close().await.expect("closed");
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test reads the ledger of its own store"
)]
async fn counts(file: &Path) -> (i64, i64) {
    let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(file))
        .await
        .expect("the file");
    let ledger: i64 = angzarr_store_sqlite::sqlx::query("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(&mut conn)
        .await
        .expect("the ledger")
        .get(0);
    let events: i64 = angzarr_store_sqlite::sqlx::query("SELECT COUNT(*) FROM events")
        .fetch_one(&mut conn)
        .await
        .expect("the events")
        .get(0);
    conn.close().await.expect("closed");
    (ledger, events)
}

#[expect(
    clippy::disallowed_methods,
    reason = "the daemon's own open of its store, as it makes it, on a store of a test's own"
)]
#[tokio::test(flavor = "multi_thread")]
async fn a_store_of_the_old_pin_is_migrated_by_the_open_and_keeps_what_it_held() {
    let dir = TestDir::new("old-store-migrated");
    let file = dir.path().join("daemon.db");
    old_store(&file).await;
    assert_eq!(
        counts(&file).await,
        (27, 1),
        "the store as the old pin left it"
    );
    let opened = connect::to_write(&file, &connect::Settings::default()).await;
    drop(opened.expect("the open migrates it"));
    assert_eq!(
        counts(&file).await,
        (31, 1),
        "migrations 0028 to 0031 are added, the event stays"
    );
}

#[expect(
    clippy::disallowed_methods,
    reason = "the daemon's own open of its store, as it makes it, on a store of a test's own"
)]
#[tokio::test(flavor = "multi_thread")]
async fn a_store_whose_applied_migration_is_not_the_one_of_this_build_is_refused_and_left_as_it_was(
) {
    let dir = TestDir::new("old-store-changed");
    let file = dir.path().join("daemon.db");
    old_store(&file).await;
    let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&file))
        .await
        .expect("the file");
    angzarr_store_sqlite::sqlx::query(
        "UPDATE _sqlx_migrations SET checksum = x'00' WHERE version = 3",
    )
    .execute(&mut conn)
    .await
    .expect("a ledger that says another migration");
    conn.close().await.expect("closed");
    let refused = connect::to_write(&file, &connect::Settings::default())
        .await
        .err()
        .expect("refused");
    let said = format!("{refused:?}");
    assert!(
        said.contains("MigrationChanged") || said.contains("migration-changed"),
        "{said}"
    );
    assert_eq!(counts(&file).await, (27, 1), "nothing was changed");
}
