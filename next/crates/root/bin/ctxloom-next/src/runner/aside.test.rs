//! Setting a damaged record aside: moved whole and unchanged, never over an earlier one, told, and nothing else touched.

#![allow(
    clippy::disallowed_methods,
    reason = "a test makes files in its own directory and reads them back, to see what became of them"
)]

use std::path::Path;

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn worker() -> WorkerName {
    WorkerName::from("brisk-copper-moth")
}

const GARBAGE: &[u8] = b"this is not a database, and it is long enough to be a header of one";

fn home(name: &str) -> (TestDir, Places, PathBuf) {
    let dir = TestDir::new(name);
    let places = Places::at(dir.path().join("data")).unwrap();
    let runs = places.runs_dir(&worker()).unwrap();
    std::fs::create_dir_all(&runs).unwrap();
    (dir, places, runs)
}

async fn sound(file: &Path) {
    let held = angzarr_store_sqlite::connect::to_write(
        file,
        &angzarr_store_sqlite::connect::Settings::default(),
    )
    .await
    .unwrap();
    held.close().await;
}

/// The damaged record moves, byte for byte, to a name that is no run's, and the sound ones stay.
#[tokio::test]
async fn a_damaged_record_is_moved_unchanged_and_a_sound_one_stays() {
    let (_dir, places, runs) = home("aside-moves");
    let damaged = runs.join("brisk-copper-moth.2.db");
    std::fs::write(&damaged, GARBAGE).unwrap();
    let kept = runs.join("brisk-copper-moth.1.db");
    sound(&kept).await;
    let moved = set_aside(&fs(), &places, &worker()).await.unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].from, damaged);
    assert!(!damaged.exists(), "it is no longer in its place");
    assert_eq!(std::fs::read(&moved[0].to).unwrap(), GARBAGE);
    assert!(
        !moved[0].to.to_string_lossy().ends_with(".db"),
        "no run is read from it"
    );
    assert!(kept.exists(), "a sound record is left");
}

/// A second time never goes over the first: its name is another, and the first is as it was.
#[tokio::test]
async fn a_second_record_set_aside_never_overwrites_an_earlier_one() {
    let (_dir, places, runs) = home("aside-twice");
    let file = runs.join("brisk-copper-moth.1.db");
    std::fs::write(&file, GARBAGE).unwrap();
    let first = set_aside(&fs(), &places, &worker())
        .await
        .unwrap()
        .remove(0);
    let other: &[u8] = b"another damaged file, of another content, which is no database either";
    std::fs::write(&file, other).unwrap();
    let second = set_aside(&fs(), &places, &worker())
        .await
        .unwrap()
        .remove(0);
    assert_ne!(first.to, second.to);
    assert_eq!(std::fs::read(&first.to).unwrap(), GARBAGE);
    assert_eq!(std::fs::read(&second.to).unwrap(), other);
}

/// No damaged record is an answer, not a success with nothing done; and nothing that is not damaged is moved.
#[tokio::test]
async fn with_nothing_damaged_nothing_is_moved_and_it_is_said() {
    let (_dir, places, runs) = home("aside-nothing");
    let kept = runs.join("brisk-copper-moth.1.db");
    sound(&kept).await;
    let told = set_aside(&fs(), &places, &worker()).await.unwrap_err();
    assert_eq!(told.code(), "ctxloom-next-nothing-damaged");
    assert!(kept.exists());
}

/// What SQLite keeps beside a record goes with it.
#[tokio::test]
async fn what_lies_beside_a_damaged_record_goes_with_it() {
    let (_dir, places, runs) = home("aside-companions");
    let file = runs.join("brisk-copper-moth.1.db");
    std::fs::write(&file, GARBAGE).unwrap();
    std::fs::write(runs.join("brisk-copper-moth.1.db-wal"), b"log").unwrap();
    let moved = set_aside(&fs(), &places, &worker())
        .await
        .unwrap()
        .remove(0);
    let mut wal = moved.to.clone().into_os_string();
    wal.push("-wal");
    assert_eq!(std::fs::read(PathBuf::from(wal)).unwrap(), b"log");
    assert!(!runs.join("brisk-copper-moth.1.db-wal").exists());
}

/// What `set-aside-record` only looks at it does not bring forward: an older record that is sound stays as it is, and is told so.
#[tokio::test]
async fn an_older_sound_record_is_looked_at_and_not_migrated() {
    let (dir, places, runs) = home("aside-older");
    let file = runs.join("brisk-copper-moth.1.db");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../adapters/driven/run-records/tests/fixtures/mvp-9dc54160b-run.db"),
        &file,
    )
    .unwrap();
    let before = std::fs::read(&file).unwrap();
    let told = set_aside(&fs(), &places, &worker()).await.unwrap_err();
    assert_eq!(told.code(), "ctxloom-next-nothing-damaged");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "not a byte of it changed"
    );
    drop(dir);
}

/// What runs holds its record, and the lock of the worker is taken for the move: while another holds it nothing is moved, and a run that
/// starts while the move is made finds it held (review of 28 December, second round, S4).
#[tokio::test]
async fn a_worker_whose_lock_is_held_is_refused_and_nothing_is_moved() {
    let (_dir, places, runs) = home("aside-held");
    let damaged = runs.join("brisk-copper-moth.2.db");
    std::fs::write(&damaged, GARBAGE).unwrap();
    let locks = FileLocks::new(places.clone(), fs());
    let held = locks.take(&worker()).expect("the lock is free");
    let refused = set_aside(&fs(), &places, &worker()).await.unwrap_err();
    assert_eq!(refused.code(), coded_diagnostic::code!("set-aside-in-use"));
    assert!(damaged.exists(), "nothing was moved");
    drop(held);
    set_aside(&fs(), &places, &worker())
        .await
        .expect("the lock is free again, and the lock is let go after the move");
    let again = locks.take(&worker());
    assert!(again.is_ok(), "the move let the lock go");
}

/// The runs of a worker are in the directories of its sessions (a dot is a file's underscore), not in one of the worker's own: a record
/// that is damaged there is found and moved, each directory under the lock of its own place.
#[tokio::test]
async fn a_damaged_record_in_the_directory_of_a_session_of_the_worker_is_found_and_moved() {
    let dir = TestDir::new("aside-sessions");
    let places = Places::at(dir.path().join("data")).unwrap();
    let place = |n: u32| WorkerName::from(format!("brisk-copper-moth_{n}"));
    let (first, second) = (
        places.runs_dir(&place(1)).unwrap(),
        places.runs_dir(&place(2)).unwrap(),
    );
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    sound(&first.join("brisk-copper-moth.1.1.db")).await;
    let damaged = second.join("brisk-copper-moth.2.1.db");
    std::fs::write(&damaged, GARBAGE).unwrap();
    // A worker whose name begins like this one is not this one's.
    let other = places
        .runs_dir(&WorkerName::from("brisk-copper-moth-too_1"))
        .unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let alien = other.join("brisk-copper-moth-too.1.1.db");
    std::fs::write(&alien, GARBAGE).unwrap();
    let moved = set_aside(&fs(), &places, &worker()).await.unwrap();
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0].from, damaged);
    assert!(!damaged.exists());
    assert_eq!(std::fs::read(&moved[0].to).unwrap(), GARBAGE);
    assert!(alien.exists(), "another worker's record is not touched");
}
