//! Which record cannot be opened for being damaged, and which for something that setting it aside would not mend.

#![allow(
    clippy::disallowed_methods,
    reason = "a test makes files in its own directory and reads them back, to see what became of them"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use test_dir::TestDir;

use super::super::record::check;
use super::*;
use angzarr_store_sqlite::sqlx;

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new("/")).unwrap()
}

fn worker() -> WorkerName {
    WorkerName::from("brisk-copper-moth")
}

/// A record that is no database is told as damaged, with the file and what the store said.
#[tokio::test]
async fn a_file_that_is_no_database_is_damaged() {
    let dir = TestDir::new("store-damaged");
    let file = dir.path().join("brisk-copper-moth.1.db");
    std::fs::write(
        &file,
        b"this is not a database, and not even the size of a header",
    )
    .unwrap();
    let told = check(&fs(), &worker(), &file).await.unwrap_err();
    assert_eq!(told.code(), "ctxloom-next-run-record-damaged");
    let args: std::collections::BTreeMap<_, _> = told
        .args()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), format!("{v:?}")))
        .collect();
    assert!(args["file"].contains("brisk-copper-moth.1.db"), "{args:?}");
    assert!(args["worker"].contains("brisk-copper-moth"), "{args:?}");
}

/// A record with one bad page inside (the header and the schema are sound) is damaged all the same: the check reads the pages, and does
/// not take such a record for one that has no events (review of 28 December, finding 3).
#[tokio::test]
async fn a_record_with_one_bad_page_inside_is_damaged() {
    let dir = TestDir::new("store-bad-page");
    let file = dir.path().join("brisk-copper-moth.1.db");
    use sqlx::{ConnectOptions as _, Connection as _};
    let mut held = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&file)
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Delete)
        .connect()
        .await
        .unwrap();
    sqlx::query("CREATE TABLE events (root TEXT NOT NULL, sequence INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY (root, sequence))")
        .execute(&mut held)
        .await
        .unwrap();
    let blob = vec![7_u8; 1000];
    for n in 0..2000_i64 {
        sqlx::query("INSERT INTO events VALUES ('r', ?, ?)")
            .bind(n)
            .bind(&blob)
            .execute(&mut held)
            .await
            .unwrap();
    }
    held.close().await.unwrap();
    check(&fs(), &worker(), &file).await.expect("sound before");
    // One page in the middle is overwritten with noise: the header and the schema page are untouched.
    let mut bytes = std::fs::read(&file).unwrap();
    let page = 4096;
    assert!(bytes.len() > page * 40, "{} bytes", bytes.len());
    for byte in &mut bytes[page * 20..page * 21] {
        *byte = 0xA7;
    }
    std::fs::write(&file, bytes).unwrap();
    let told = check(&fs(), &worker(), &file).await.unwrap_err();
    assert_eq!(told.code(), "ctxloom-next-run-record-damaged");
}

/// No file is no fault, and a store that was made and closed opens.
#[tokio::test]
async fn a_missing_file_and_a_sound_store_open() {
    let dir = TestDir::new("store-sound");
    let missing = dir.path().join("gone.db");
    check(&fs(), &worker(), &missing).await.unwrap();
    let sound = dir.path().join("sound.db");
    let held = connect::to_write(&sound, &connect::Settings::default())
        .await
        .unwrap();
    held.close().await;
    check(&fs(), &worker(), &sound).await.unwrap();
}

/// A file that cannot be read for want of a right is no damage: moving it away would mend nothing, and the person is not offered it.
#[tokio::test]
async fn a_file_without_the_right_to_read_it_is_not_damaged() {
    let dir = TestDir::new("store-denied");
    let file = dir.path().join("sound.db");
    let held = connect::to_write(&file, &connect::Settings::default())
        .await
        .unwrap();
    held.close().await;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::File::open(&file).is_ok();
    let told = check(&fs(), &worker(), &file).await;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    if readable {
        // Whoever may read it all the same (a superuser) cannot show the difference.
        return;
    }
    let told = told.unwrap_err();
    assert_ne!(told.code(), "ctxloom-next-run-record-damaged");
}

mod stop_first {
    use std::sync::Mutex;

    use angzarr_embedded::angzarr_proto::google::rpc::Code;
    use angzarr_embedded::angzarr_proto::Any;
    use angzarr_embedded::v1::CommandPage;

    use super::super::*;

    /// A coordinator that says in what order things were done: what it recorded, and what was acted on.
    struct Said {
        order: Arc<Mutex<Vec<&'static str>>>,
        fails: bool,
    }

    impl CommandHandlerCoordinatorService for Said {
        fn handle<'a>(
            &'a self,
            _: &'a CommandBook,
            _: Deadline,
        ) -> BoxFuture<'a, Result<CommandResult, CodedError>> {
            Box::pin(async move {
                if self.fails {
                    self.order.lock().unwrap().push("could not record");
                    Err(CodedError::new(Code::Internal, "disk-full", []))
                } else {
                    self.order.lock().unwrap().push("recorded");
                    Ok(CommandResult::default())
                }
            })
        }
        fn handle_sync<'a>(
            &'a self,
            _: &'a HandleSyncRequest,
            _: Deadline,
        ) -> BoxFuture<'a, Result<CommandSyncResult, CodedError>> {
            unreachable!("not used")
        }
        fn record<'a>(
            &'a self,
            _: &'a ReferenceBook,
            _: Deadline,
        ) -> BoxFuture<'a, Result<Accepted, CodedError>> {
            unreachable!("not used")
        }
        fn record_sync<'a>(
            &'a self,
            _: &'a RecordSyncRequest,
            _: Deadline,
        ) -> BoxFuture<'a, Result<AcceptedSync, CodedError>> {
            unreachable!("not used")
        }
    }

    fn stop() -> CommandBook {
        CommandBook {
            cover: None,
            page: Some(CommandPage {
                payload: Some(Any {
                    type_url: format!("/{STOP_RUN}"),
                    value: Vec::new().into(),
                }),
                ..CommandPage::default()
            }),
        }
    }

    async fn order_of(fails: bool) -> Vec<&'static str> {
        let order = Arc::new(Mutex::new(Vec::new()));
        let acting = Arc::clone(&order);
        let wrapped = ActsOnStop::over(
            Said {
                order: Arc::clone(&order),
                fails,
            },
            Arc::new(move || acting.lock().unwrap().push("acted")),
        );
        let _ = wrapped.handle(&stop(), Deadline::NONE).await;
        let done = order.lock().unwrap().clone();
        done
    }

    /// The record knows of a stop before the agent does: what is recorded is acted on after, by the run's own reactor, and the stop
    /// that comes first is the one that stops the hand-over of what waits.
    #[tokio::test]
    async fn a_stop_that_can_be_recorded_is_recorded_before_the_agent_is_touched() {
        assert_eq!(order_of(false).await, ["recorded"]);
    }

    /// A stop that cannot be recorded (no room on the disk) is acted on all the same, after the record has said so.
    #[tokio::test]
    async fn a_stop_that_cannot_be_recorded_is_acted_on_after_the_refusal() {
        assert_eq!(order_of(true).await, ["could not record", "acted"]);
    }
}

/// A copy of a run's record that the program before the move to angzarr 878a546 wrote (its ledger is older than this build's), in
/// `dir`, and the newest migration that its ledger holds, looked at without opening the store.
fn older_record(dir: &TestDir, name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../adapters/driven/run-records/tests/fixtures/mvp-9dc54160b-run.db");
    let to = dir.path().join(name);
    std::fs::copy(from, &to).unwrap();
    to
}

async fn newest_migration(file: &Path) -> i64 {
    use angzarr_store_sqlite::sqlx::Connection as _;
    let mut one = connect::reading(file, &connect::Settings::default())
        .await
        .unwrap();
    let newest = sqlx::query_scalar::<_, i64>("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&mut one)
        .await
        .unwrap();
    one.close().await.unwrap();
    newest
}

/// Looking at a record, as `check` does for the setting aside and the start of a run, brings nothing forward: the record of a runner
/// that lives, or one that is about to be opened by the writer that owns it, keeps the form that it has.
#[tokio::test]
async fn a_look_at_an_older_record_migrates_nothing() {
    let dir = TestDir::new("store-older");
    let file = older_record(&dir, "brisk-copper-moth.1.db");
    let before = newest_migration(&file).await;
    check(&fs(), &worker(), &file)
        .await
        .expect("an older record is no damage");
    assert_eq!(newest_migration(&file).await, before);
}
