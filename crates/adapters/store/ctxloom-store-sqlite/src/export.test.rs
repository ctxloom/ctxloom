//! The store's export: written beside the store, never over a file, from a copy, refused where
//! the transfer refuses.

use std::path::Path;
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::{EventStore as _, Outbox as _, OutboxEntry, Uuid, Write};
use angzarr_embedded::Any;
use coded_diagnostic::Diagnostic as _;
use file_system::{Fs, Rooted};

use super::EXPORT_FILE_NAME;
use crate::{ExportError, Stores};

const HOME: &str = "/home/u/.ctxloom";
const DB: &str = "/home/u/.ctxloom/ctxloom.db";

fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

/// A store of one fresh file under a temporary home, closed.
async fn rested() -> (Arc<Rooted>, Stores) {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at(HOME));
    stores.open().await.unwrap().close().await.unwrap();
    (fs, stores)
}

/// The ledger and schema of the export THIS BUILD makes of a store of its own: the migrations it
/// ships and the export schema its transfer writes, read from the export itself so the next
/// migration or schema of angzarr makes no literal stale.
async fn built_ledger_and_schema() -> (Vec<u64>, u32) {
    let (fs, stores) = rested().await;
    let exported = stores.export(None).await.unwrap();
    let text = fs.read_to_string(&exported.path).unwrap();
    let pool = angzarr_store_transfer::descriptor_pool(&[super::DESCRIPTORS]).unwrap();
    let made =
        angzarr_store_transfer::check(text.as_bytes(), &pool).expect("the build's export loads");
    (made.ledger, made.to)
}

/// The names in the home, sorted.
fn names(fs: &Rooted) -> Vec<String> {
    let mut found: Vec<String> = fs
        .read_dir(Path::new(&at(HOME)))
        .unwrap()
        .into_iter()
        .filter_map(|entry| entry.name.to_str().map(str::to_string))
        .collect();
    found.sort();
    found
}

/// An export is written beside the store under its fixed name, its header first, its end last.
#[tokio::test]
async fn test_an_export_is_written_beside_the_store_under_its_fixed_name() {
    let (fs, stores) = rested().await;
    let exported = stores.export(None).await.unwrap();
    assert_eq!(exported.path, Path::new(&at(HOME)).join(EXPORT_FILE_NAME));
    assert_eq!(EXPORT_FILE_NAME, "ctxloom.db.export.jsonl");
    let text = fs.read_to_string(&exported.path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.first().unwrap().contains("\"header\""), "{text}");
    assert!(lines.last().unwrap().contains("\"end\""), "{text}");
}

/// The store is never changed: its bytes are the same, and nothing is made beside it but the
/// export (the scratch copy is gone).
#[tokio::test]
async fn test_the_source_is_unchanged_and_only_the_export_is_new() {
    let (fs, stores) = rested().await;
    let before = fs.read(Path::new(&at(DB))).unwrap();
    let names_before = names(&fs);
    stores.export(None).await.unwrap();
    assert_eq!(fs.read(Path::new(&at(DB))).unwrap(), before);
    let mut expected = names_before;
    expected.push(EXPORT_FILE_NAME.to_string());
    expected.sort();
    assert_eq!(names(&fs), expected);
}

/// An existing target is refused and left as it was, whether it is the default or a named one.
#[tokio::test]
async fn test_an_existing_target_is_refused_and_left_as_it_was() {
    let (fs, stores) = rested().await;
    let named = Path::new(&at(HOME)).join("mine.jsonl");
    fs.write_atomic(
        &named,
        b"mine",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let refused = stores.export(Some(&named)).await.unwrap_err();
    assert!(
        matches!(refused, ExportError::TargetExists { .. }),
        "{refused}"
    );
    assert_eq!(fs.read(&named).unwrap(), b"mine");
    stores.export(None).await.unwrap();
    let again = stores.export(None).await.unwrap_err();
    assert_eq!(again.code(), "ctxloom-store-sqlite-export-target-exists");
}

/// Where there is no store there is nothing to export, and nothing is made.
#[tokio::test]
async fn test_no_store_is_refused_and_nothing_is_made() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at(HOME));
    let refused = stores.export(None).await.unwrap_err();
    assert!(matches!(refused, ExportError::NoStore { .. }), "{refused}");
    assert!(!fs.exists(Path::new(&at(HOME))).unwrap());
}

/// A pending outbox entry refuses the export, as the transfer refuses it, naming how many; no
/// export is left, and the store is as it was.
#[tokio::test]
async fn test_a_pending_outbox_is_refused_and_nothing_is_left() {
    let (fs, stores) = rested().await;
    let store = stores.open().await.unwrap();
    let entry = OutboxEntry {
        id: Uuid::from_bytes([3; 16]),
        origin: "policy".to_string(),
        message: Any {
            type_url: "type.googleapis.com/ctxloom.trust.v1.GrantTrust".to_string(),
            value: Default::default(),
        },
        edition: None,
        trigger: Default::default(),
    };
    store
        .write(Write {
            owner: "policy",
            events: None,
            marks: &[],
            outbox: &[entry],
            cleared: &[],
            dead_letters: &[],
            removed_letters: &[],
            claimed: &[],
            parks: &[],
            feed_parks: &[],
            reactor_state: None,
        })
        .await
        .unwrap();
    assert_eq!(store.pending(10).await.unwrap().len(), 1);
    store.close().await.unwrap();
    let before = fs.read(Path::new(&at(DB))).unwrap();
    let names_before = names(&fs);
    let refused = stores.export(None).await.unwrap_err();
    assert_eq!(refused.code(), "angzarr-store-transfer-pending-outbox");
    assert_eq!(fs.read(Path::new(&at(DB))).unwrap(), before);
    assert_eq!(names(&fs), names_before);
}

/// A store the previous generation wrote cannot be opened by this build, so it is not exported by
/// it: the refusal names the previous build, the level and the store, and the store's file is as
/// it was, with nothing made beside it.
#[tokio::test]
async fn test_a_store_of_the_previous_generation_is_refused_naming_the_previous_build() {
    const OLD: &[u8] = include_bytes!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db"
    );
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at(HOME));
    fs.create_dir_all(Path::new(&at(HOME)), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        Path::new(&at(DB)),
        OLD,
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let names_before = names(&fs);
    let refused = stores.export(None).await.unwrap_err();
    assert!(
        matches!(refused, ExportError::PreviousGeneration { level: 7, .. }),
        "{refused}"
    );
    assert_eq!(
        refused.code(),
        "ctxloom-store-sqlite-export-previous-generation"
    );
    assert_eq!(fs.read(Path::new(&at(DB))).unwrap(), OLD);
    assert_eq!(names(&fs), names_before);
}

/// The export this generation's frozen store made at angzarr 9786f60 (ledger 1 to 11, before the
/// outbox trigger column of migration 0012) is read by the transfer's import as the export now
/// made is: the header's ledger is information, and the rows are the same.
#[tokio::test]
async fn test_an_export_from_before_migration_12_is_read_as_the_current_one_is() {
    const OLD: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current-9786f60.export.jsonl"
    );
    const NOW: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current.export.jsonl"
    );
    let pool = angzarr_store_transfer::descriptor_pool(&[super::DESCRIPTORS]).unwrap();
    let old = angzarr_store_transfer::check(OLD.as_bytes(), &pool).expect("the old export loads");
    let now = angzarr_store_transfer::check(NOW.as_bytes(), &pool).expect("the new export loads");
    assert_eq!(old.ledger, (1..=11).collect::<Vec<u64>>());
    let (built, schema) = built_ledger_and_schema().await;
    assert_eq!(
        now.ledger, built,
        "the current fixture is this build's export"
    );
    assert_eq!(now.to, schema);
    assert!(!old.rows.is_empty());
    assert_eq!(old.rows, now.rows, "the rows are the same");
    assert!(old.left_out.is_empty());
    assert_eq!(
        (old.from, old.to),
        (3, schema),
        "the transfer lifts schema 3 to the current one"
    );
}

/// The export this generation's frozen store made at angzarr 70b81a4 (export schema 3, ledger 1 to
/// 12, before the runtime-store migration 0013) is read by the transfer's import as the export now
/// made is: the rows are the same, and the transfer's own steps lift schema 3 to the current one.
#[tokio::test]
async fn test_an_export_of_schema_3_is_read_as_the_current_one_is() {
    const OLD: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current-70b81a4.export.jsonl"
    );
    const NOW: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current.export.jsonl"
    );
    let pool = angzarr_store_transfer::descriptor_pool(&[super::DESCRIPTORS]).unwrap();
    let old = angzarr_store_transfer::check(OLD.as_bytes(), &pool).expect("the old export loads");
    let now = angzarr_store_transfer::check(NOW.as_bytes(), &pool).expect("the new export loads");
    assert_eq!(old.ledger, (1..=12).collect::<Vec<u64>>());
    let (built, schema) = built_ledger_and_schema().await;
    assert_eq!(
        now.ledger, built,
        "the current fixture is this build's export"
    );
    assert_eq!(now.to, schema);
    assert!(!old.rows.is_empty());
    assert_eq!(old.rows, now.rows, "the rows are the same");
    assert!(old.left_out.is_empty());
    assert_eq!(
        (old.from, old.to),
        (3, schema),
        "the transfer lifts schema 3 to the current one"
    );
}

/// The export this generation's frozen store made at angzarr baa6647 (export schema 4, ledger 1 to
/// 13, before the dead letters were kept by id) is read by the transfer's import as the export now
/// made is: the rows are the same, and the transfer's own step lifts schema 4 to the current one.
#[tokio::test]
async fn test_an_export_of_schema_4_is_read_as_the_current_one_is() {
    const OLD: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current-baa6647.export.jsonl"
    );
    const NOW: &str = include_str!(
        "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-current.export.jsonl"
    );
    let pool = angzarr_store_transfer::descriptor_pool(&[super::DESCRIPTORS]).unwrap();
    let old = angzarr_store_transfer::check(OLD.as_bytes(), &pool).expect("the old export loads");
    let now = angzarr_store_transfer::check(NOW.as_bytes(), &pool).expect("the new export loads");
    assert_eq!(old.ledger, (1..=13).collect::<Vec<u64>>());
    let (built, schema) = built_ledger_and_schema().await;
    assert_eq!(
        now.ledger, built,
        "the current fixture is this build's export"
    );
    assert_eq!(now.to, schema);
    assert!(!old.rows.is_empty());
    assert_eq!(old.rows, now.rows, "the rows are the same");
    assert!(old.left_out.is_empty());
    assert_eq!(
        (old.from, old.to),
        (4, schema),
        "the transfer lifts schema 4 to the current one"
    );
}
