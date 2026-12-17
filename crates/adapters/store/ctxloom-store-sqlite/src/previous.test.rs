//! The refusal of the previous generation's store: judged on a copy, refused with its level, and
//! left as the previous build left it.

use std::path::PathBuf;
use std::sync::Arc;

use file_system::{Fs, Rooted};

use crate::{StoreOpenError, Stores};

/// The previous generation's store, as the previous build left it closed: db, log and shared
/// memory (`fixtures/store/ctxloom-migration-7.*`).
const OLD_DB: &[u8] =
    include_bytes!("../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db");
const OLD_WAL: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-wal"
);
const OLD_SHM: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-shm"
);

const HOME: &str = "/home/u/.ctxloom";

fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

fn home() -> PathBuf {
    PathBuf::from(at(HOME))
}

/// The previous generation's store under the home.
fn planted(fs: &Rooted) {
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

/// A store of this generation is not judged previous, and nothing is made.
#[tokio::test]
async fn test_a_current_store_is_not_previous_and_nothing_is_made() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at(HOME));
    stores.open().await.unwrap().close().await.unwrap();
    let before = names(&fs);
    assert_eq!(stores.previous_level().await.unwrap(), None);
    assert_eq!(names(&fs), before);
}

/// Where there is no store there is no previous generation's.
#[tokio::test]
async fn test_no_store_is_not_previous() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at(HOME));
    assert_eq!(stores.previous_level().await.unwrap(), None);
    assert!(!fs.exists(&home()).unwrap());
}

/// The previous generation's store is judged on a copy: its level is named, the store, its log and
/// its shared memory are as the build left them, and the copy is gone.
#[tokio::test]
async fn test_a_previous_store_is_judged_on_a_copy_and_left_as_it_was() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs);
    let before = names(&fs);
    let level = Stores::new(fs.clone(), at(HOME))
        .previous_level()
        .await
        .unwrap();
    assert_eq!(level, Some(7));
    assert_eq!(fs.read(&home().join("ctxloom.db")).unwrap(), OLD_DB);
    assert_eq!(fs.read(&home().join("ctxloom.db-wal")).unwrap(), OLD_WAL);
    assert_eq!(fs.read(&home().join("ctxloom.db-shm")).unwrap(), OLD_SHM);
    assert_eq!(names(&fs), before, "the copy is removed");
}

/// Opening an old store is refused, naming the level, and the store is as it was: opened by this
/// build it would have been backed up and refused.
#[tokio::test]
async fn test_open_refuses_an_old_store_and_leaves_it() {
    let fs = Arc::new(Rooted::temp().unwrap());
    planted(&fs);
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
    assert_eq!(fs.read(&home().join("ctxloom.db")).unwrap(), OLD_DB);
    assert_eq!(names(&fs), before);
}
