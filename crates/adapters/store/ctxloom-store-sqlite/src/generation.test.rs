//! A store file is judged old or current by angzarr's read-only probes, on a copy.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Rooted};

use super::{judge, Generation};
use crate::Stores;

/// The frozen store of angzarr's migrations 1 to 7, written by the previous generation (a
/// `ctxloom test seed-session` run): its pages are in the earlier wire.
const OLD_DB: &[u8] =
    include_bytes!("../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db");
const OLD_WAL: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-wal"
);
const OLD_SHM: &[u8] = include_bytes!(
    "../../../../root/bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-shm"
);

/// The OS path of `path` on `fs`, which SQLite opens.
fn real(fs: &Rooted, path: &str) -> std::path::PathBuf {
    fs.real_path(Path::new(&os::host().flavor().from_top(path)))
        .unwrap()
}

/// The previous generation's store, planted as `/store/old.db` with its log and shared memory.
fn planted_old(fs: &Rooted) -> std::path::PathBuf {
    for (name, bytes) in [
        ("old.db", OLD_DB),
        ("old.db-wal", OLD_WAL),
        ("old.db-shm", OLD_SHM),
    ] {
        let at = os::host().flavor().from_top(&format!("/store/{name}"));
        fs.create_dir_all(
            Path::new(&os::host().flavor().from_top("/store")),
            os::Mode::from_bits(0o755),
        )
        .unwrap();
        fs.write_atomic(
            Path::new(&at),
            bytes,
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .unwrap();
    }
    real(fs, "/store/old.db")
}

/// Where there is no file there is nothing to judge.
#[tokio::test]
async fn test_no_file_is_absent() {
    let fs = Rooted::temp().unwrap();
    let nowhere = real(&fs, "/nowhere/ctxloom.db");
    assert_eq!(judge(&nowhere).await.unwrap(), Generation::Absent);
}

/// A store this build made is current, and judging it changes none of its bytes.
#[tokio::test]
async fn test_a_store_this_build_made_is_current() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), os::host().flavor().from_top("/home/u/.ctxloom"));
    stores.open().await.unwrap().close().await.unwrap();
    let live = stores.path();
    let before = fs.read(&live).unwrap();
    let judged = judge(&fs.real_path(&live).unwrap()).await.unwrap();
    assert_eq!(judged, Generation::Current);
    assert_eq!(fs.read(&live).unwrap(), before);
}

/// The previous generation's store (ledger 1 to 7, pages in the earlier wire) is judged previous
/// at its top level, whose ledger is a prefix of this build's: it is the wire that tells it.
#[tokio::test]
async fn test_the_frozen_migration_7_store_is_judged_previous_at_level_7() {
    let fs = Rooted::temp().unwrap();
    let old = planted_old(&fs);
    assert_eq!(
        judge(&old).await.unwrap(),
        Generation::Previous { level: 7 }
    );
}
