//! The carry of the previous generation's store: rewritten, imported into a fresh store, and the
//! old store kept beside it. The rewrite is a stand-in that names only the events that changed
//! package: the caller of a carry hands in its own.

use std::path::PathBuf;
use std::sync::Arc;

use coded_diagnostic::Diagnostic as _;
use file_system::{Fs, Rooted};
use serde_json::Value;

use super::{Rewrite, RewriteRefused};
use crate::{judge, CarryError, Generation, StoreOpenError, Stores};

/// The previous generation's store, as the previous build left it closed: db, log and shared
/// memory (`fixtures/store/ctxloom-migration-7.*`, with the export that build's verb made).
const OLD_DB: &[u8] =
    include_bytes!("../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db");
const OLD_WAL: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-wal"
);
const OLD_SHM: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-shm"
);
const SEED: &str = include_str!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.export.jsonl"
);

const HOME: &str = "/home/u/.ctxloom";

fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

fn home() -> PathBuf {
    PathBuf::from(at(HOME))
}

/// A rewrite that renames the events that left the sessions package (and the claims that left
/// their domains' packages for packages of their own), and nothing else.
fn moves() -> Rewrite {
    fn moved(value: &Value) -> Value {
        match value {
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(key, value)| {
                        let carried = match (key.as_str(), value) {
                            ("@type", Value::String(url)) => Value::String(
                                url.replace(
                                    "ctxloom.sessions.v1.ProjectNameClaimed",
                                    "ctxloom.projects.names.v1.ProjectNameClaimed",
                                )
                                .replace(
                                    "ctxloom.sessions.v1.Claimed",
                                    "ctxloom.sessions.names.v1.Claimed",
                                )
                                .replace(
                                    "ctxloom.sessions.v1.ProjectNamed",
                                    "ctxloom.projects.v1.ProjectNamed",
                                )
                                .replace(
                                    "ctxloom.sessions.v1.PromptSubmitted",
                                    "ctxloom.runs.v1.PromptSubmitted",
                                ),
                            ),
                            _ => moved(value),
                        };
                        (key.clone(), carried)
                    })
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(moved).collect()),
            other => other.clone(),
        }
    }
    Arc::new(|record| Ok(moved(record)))
}

/// A rewrite that carries nothing: every record as it was.
fn unchanged() -> Rewrite {
    Arc::new(|record| Ok(record.clone()))
}

/// A rewrite that refuses a minted session.
fn refusing() -> Rewrite {
    Arc::new(|record| {
        if record.to_string().contains("SessionMinted") {
            return Err(RewriteRefused {
                code: "stand-in-refused".to_string(),
                text: "no minted session".to_string(),
            });
        }
        Ok(record.clone())
    })
}

fn stamp() -> super::Stamp {
    Arc::new(|| "T0".to_string())
}

fn stores(fs: &Arc<Rooted>, rewrite: Rewrite) -> Stores {
    Stores::new(fs.clone(), at(HOME))
        .with_carry(rewrite)
        .with_stamp(stamp())
}

/// The previous generation's store under the home, with its export beside it when asked.
fn planted(fs: &Rooted, export: bool) {
    fs.create_dir_all(&home(), os::Mode::from_bits(0o700))
        .unwrap();
    let put = |name: &str, bytes: &[u8]| {
        fs.write_atomic(
            &home().join(name),
            bytes,
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .unwrap();
    };
    put("ctxloom.db", OLD_DB);
    put("ctxloom.db-wal", OLD_WAL);
    put("ctxloom.db-shm", OLD_SHM);
    if export {
        put("ctxloom.db.export.jsonl", SEED.as_bytes());
    }
}

fn names(fs: &Rooted) -> Vec<String> {
    let mut found: Vec<String> = fs
        .read_dir(&home())
        .unwrap()
        .into_iter()
        .filter_map(|entry| entry.name.to_str().map(str::to_string))
        .collect();
    found.sort();
    found
}

/// The store, its log and its shared memory are as the previous build left them.
fn old_is_untouched(fs: &Rooted) {
    assert_eq!(fs.read(&home().join("ctxloom.db")).unwrap(), OLD_DB);
    assert_eq!(fs.read(&home().join("ctxloom.db-wal")).unwrap(), OLD_WAL);
    assert_eq!(fs.read(&home().join("ctxloom.db-shm")).unwrap(), OLD_SHM);
}

fn scratch(fs: &Rooted) -> Vec<String> {
    names(fs)
        .into_iter()
        .filter(|name| name.starts_with("carry-"))
        .collect()
}

/// A store of this generation is not carried, and nothing is made.
#[tokio::test]
async fn test_a_current_store_is_not_carried_and_nothing_is_made() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = stores(&fs, moves());
    stores.open().await.unwrap().close().await.unwrap();
    let before = names(&fs);
    assert_eq!(stores.carry().await.unwrap(), None);
    assert_eq!(names(&fs), before);
}

/// Where there is no store there is nothing to carry.
#[tokio::test]
async fn test_no_store_is_not_carried() {
    let fs = Arc::new(Rooted::temp().unwrap());
    assert_eq!(stores(&fs, moves()).carry().await.unwrap(), None);
    assert!(!fs.exists(&home()).unwrap());
}

/// The previous generation's store, with its export beside it, is carried: the new store is
/// current and holds the six pages the export held, and the old store, its log and its shared
/// memory are kept under their names stamped `pre-7-T0` and never changed; the export is kept
/// and nothing of the carry's scratch is left.
#[tokio::test]
async fn test_an_old_store_with_its_export_is_carried_and_the_old_one_is_kept() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let stores = stores(&fs, moves());
    let carried = stores
        .carry()
        .await
        .unwrap()
        .expect("an old store is carried");
    assert_eq!(carried.pages, 6);
    assert_eq!(carried.kept, home().join("ctxloom.db.pre-7-T0"));
    assert_eq!(fs.read(&carried.kept).unwrap(), OLD_DB);
    assert_eq!(
        fs.read(&home().join("ctxloom.db-wal.pre-7-T0")).unwrap(),
        OLD_WAL
    );
    assert_eq!(
        fs.read(&home().join("ctxloom.db-shm.pre-7-T0")).unwrap(),
        OLD_SHM
    );
    let live = fs.real_path(&stores.path()).unwrap();
    assert_eq!(judge(&live).await.unwrap(), Generation::Current);
    assert_eq!(
        fs.read(&home().join("ctxloom.db.export.jsonl")).unwrap(),
        SEED.as_bytes(),
        "the export is kept"
    );
    assert!(scratch(&fs).is_empty(), "{:?}", names(&fs));
    assert_eq!(
        names(&fs)
            .into_iter()
            .filter(|name| name.starts_with("ctxloom.db.pre-"))
            .count(),
        1,
        "one kept store: {:?}",
        names(&fs)
    );
}

/// A second carry finds a store that is current and does nothing.
#[tokio::test]
async fn test_a_carried_store_is_not_carried_again() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let stores = stores(&fs, moves());
    stores.carry().await.unwrap().unwrap();
    let before = names(&fs);
    assert_eq!(stores.carry().await.unwrap(), None);
    assert_eq!(names(&fs), before);
}

/// An old store with no export beside it is refused, naming the step, and its bytes, log and
/// shared memory are as they were, with nothing made.
#[tokio::test]
async fn test_an_old_store_without_its_export_is_refused_and_left_byte_identical() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, false);
    let before = names(&fs);
    let refused = stores(&fs, moves()).carry().await.unwrap_err();
    assert!(
        matches!(refused, CarryError::NoExport { level: 7, .. }),
        "{refused}"
    );
    assert_eq!(refused.code(), "ctxloom-store-sqlite-carry-no-export");
    old_is_untouched(&fs);
    assert_eq!(names(&fs), before);
}

/// A rewrite that refuses a record stops the carry, naming the line; the old store is as it was,
/// nothing is kept under a `pre-` name, and the scratch stays for a reader of what went wrong.
#[tokio::test]
async fn test_a_rewrite_that_refuses_leaves_the_old_store_and_keeps_the_scratch() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let refused = stores(&fs, refusing()).carry().await.unwrap_err();
    assert!(matches!(refused, CarryError::Rewrite { .. }), "{refused}");
    old_is_untouched(&fs);
    assert_eq!(scratch(&fs).len(), 1, "{:?}", names(&fs));
    assert!(!names(&fs).iter().any(|name| name.contains(".pre-")));
}

/// A rewritten export that this build's descriptors refuse (events no proto names) stops the
/// carry before any store is made current; the old store is as it was.
#[tokio::test]
async fn test_an_export_the_descriptors_refuse_leaves_the_old_store_as_it_was() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let refused = stores(&fs, unchanged()).carry().await.unwrap_err();
    assert!(matches!(refused, CarryError::Import(_)), "{refused}");
    old_is_untouched(&fs);
    assert_eq!(scratch(&fs).len(), 1);
    assert!(!names(&fs).iter().any(|name| name.contains(".pre-")));
}

/// A name the swap would write that is taken is refused, and nothing is written over it: the old
/// store is as it was.
#[tokio::test]
async fn test_a_kept_name_that_is_taken_is_refused_and_the_old_store_is_as_it_was() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    fs.write_atomic(
        &home().join("ctxloom.db.pre-7-T0"),
        b"someone's",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let refused = stores(&fs, moves()).carry().await.unwrap_err();
    assert!(matches!(refused, CarryError::Taken { .. }), "{refused}");
    assert_eq!(
        fs.read(&home().join("ctxloom.db.pre-7-T0")).unwrap(),
        b"someone's"
    );
    old_is_untouched(&fs);
}

/// A carry that stopped between its two renames (the old store kept, the new one not yet in its
/// place) is finished by the next one: the new store is the live one, nothing is lost.
#[tokio::test]
async fn test_a_carry_is_finished_after_a_stop_between_its_two_renames() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let stores = stores(&fs, moves());
    stores.carry().await.unwrap().unwrap();
    // Put the state of the stop back: the new store in a complete scratch, none at the live name.
    let scratch_dir = home().join("carry-stopped");
    fs.create_dir_all(&scratch_dir, os::Mode::from_bits(0o700))
        .unwrap();
    fs.rename(&home().join("ctxloom.db"), &scratch_dir.join("ctxloom.db"))
        .unwrap();
    fs.write_atomic(
        &scratch_dir.join("complete"),
        b"",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    assert!(!fs.exists(&home().join("ctxloom.db")).unwrap());
    stores.carry().await.unwrap();
    let live = fs.real_path(&stores.path()).unwrap();
    assert_eq!(judge(&live).await.unwrap(), Generation::Current);
    assert!(scratch(&fs).is_empty(), "{:?}", names(&fs));
    assert_eq!(
        fs.read(&home().join("ctxloom.db.pre-7-T0")).unwrap(),
        OLD_DB
    );
}

/// Opening the store carries an old one when a carry is configured, and the open is the new
/// store.
#[tokio::test]
async fn test_open_carries_an_old_store_when_a_carry_is_configured() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let store = stores(&fs, moves()).open().await.unwrap();
    store.close().await.unwrap();
    assert_eq!(
        fs.read(&home().join("ctxloom.db.pre-7-T0")).unwrap(),
        OLD_DB
    );
}

/// Opening an old store where nothing carries it is refused, naming the level, and the store is
/// as it was: opened by this build it would have been backed up and refused.
#[tokio::test]
async fn test_open_refuses_an_old_store_where_no_carry_is_configured_and_leaves_it() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs, true);
    let before = names(&fs);
    let refused = Stores::new(fs.clone(), at(HOME))
        .open()
        .await
        .err()
        .expect("refused");
    assert!(
        matches!(refused, StoreOpenError::PreviousGeneration { level: 7, .. }),
        "{refused}"
    );
    old_is_untouched(&fs);
    assert_eq!(names(&fs), before);
}
