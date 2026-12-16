use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Rooted};

use session_ports::ProjectStores;

use super::Stores;

/// The one store's file (T14): every project's streams, under ctxloom's home.
const DB: &str = "/home/u/.ctxloom/ctxloom.db";

/// `path`, absolute and spelled the unix way (`/home/u`), as this host
/// spells it (`C:\home\u` on Windows): the home the adapter is handed and
/// the paths it shows back. A fixture's own write may stay unix-spelled, since
/// the rooted filesystem re-roots both spellings at one place.
fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

/// Whether the host lets a file still open be unlinked (unix), which the
/// held-store tests observe a reuse by; elsewhere the asking test is skipped
/// and says so, `SKIP <test>: <why>`.
fn unlinks_open_files() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: it unlinks the open database, which only unix allows",
        test.name().unwrap_or("a test")
    );
    false
}

/// Opening the store makes ctxloom's app dir and the one database under the home, and no per-
/// project directory.
#[tokio::test]
async fn test_open_makes_the_app_dir_and_the_database_under_the_home() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    stores.open().await.unwrap().close().await.unwrap();
    assert!(fs.exists(Path::new(DB)).unwrap());
    assert!(
        !fs.exists(Path::new("/home/u/.ctxloom/projects")).unwrap(),
        "no project directory is made for it"
    );
}

// ------------------------------------------------------- the ProjectStores port

fn project(id: &str) -> ports::Project {
    ports::Project {
        id: id.to_string(),
        root: None,
        store: std::path::PathBuf::from(format!("/home/u/.ctxloom/projects/{id}/state.db")),
        legacy_dissent: None,
    }
}

/// Reading is not creating: for a project with no database, open_existing finds none and does
/// not even make the app dir.
#[tokio::test]
async fn test_open_existing_finds_no_store_and_makes_none() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    assert!(
        ProjectStores::open_existing(&mut stores, &project("jolly-mute-magma"))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !fs.exists(Path::new("/home/u/.ctxloom")).unwrap(),
        "not even the app dir"
    );
}

/// A store made by a write is found by another handle's read, as another process's read would.
#[tokio::test]
async fn test_open_makes_the_store_and_a_later_open_existing_finds_it() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("jolly-mute-magma"))
        .await
        .unwrap();
    assert!(fs.exists(Path::new(DB)).unwrap());
    // Another handle, as another process's read: the file is there.
    let mut reader = super::SqliteStores::new(fs, at("/home/u/.ctxloom"));
    assert!(
        ProjectStores::open_existing(&mut reader, &project("jolly-mute-magma"))
            .await
            .unwrap()
            .is_some()
    );
}

/// Every project's streams live in the one store: a store opened for one project serves
/// another's read, a write lists its project directory for taskloom's registry, and a read
/// lists none.
#[tokio::test]
async fn test_every_project_is_served_by_the_one_store() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("jolly-mute-magma"))
        .await
        .unwrap();
    assert!(
        ProjectStores::open_existing(&mut stores, &project("brisk-tall-oak"))
            .await
            .unwrap()
            .is_some()
    );
    stores.close().await.unwrap();
    assert!(
        fs.exists(Path::new("/home/u/.ctxloom/projects/jolly-mute-magma"))
            .unwrap(),
        "a write lists its project, as taskloom's registry finds projects"
    );
    assert!(
        !fs.exists(Path::new("/home/u/.ctxloom/projects/brisk-tall-oak"))
            .unwrap(),
        "a read lists none"
    );
}

// ---------------------------------------------------------------- characterization
//
// Where the one database is, what asking makes and what it does not.

use super::{OpenError, StoreOpenError};
use angzarr_embedded::angzarr_ports::Arg as PortArg;
use angzarr_embedded::StoreError;
use coded_diagnostic::Diagnostic;
use os::Mode;

/// The store's path is the home, then the app dir, then ctxloom.db.
#[test]
fn test_the_path_is_the_home_the_app_dir_and_the_file_name() {
    let stores = Stores::new(Arc::new(Rooted::temp().unwrap()), at("/h/.ctxloom"));
    let path = stores.path();
    let parts: Vec<_> = path.iter().map(|p| p.to_str().unwrap()).collect();
    let home = at("/h");
    let mut want: Vec<&str> = Path::new(&home)
        .iter()
        .map(|p| p.to_str().unwrap())
        .collect();
    want.extend([".ctxloom", "ctxloom.db"]);
    assert_eq!(parts, want);
}

/// A relative home gives a relative store path.
#[test]
fn test_the_path_is_relative_to_a_relative_home() {
    let stores = Stores::new(Arc::new(Rooted::temp().unwrap()), "rel/home/.ctxloom");
    assert_eq!(stores.path(), Path::new("rel/home/.ctxloom/ctxloom.db"));
}

/// Opening twice reaches the same database, which open_existing then finds.
#[tokio::test]
async fn test_open_twice_is_the_same_database_and_finds_it_the_second_time() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    stores.open().await.unwrap().close().await.unwrap();
    stores.open().await.unwrap().close().await.unwrap();
    let found = stores.open_existing().await.unwrap().expect("there");
    found.close().await.unwrap();
}

/// An app dir with no database yet is not a store: open_existing finds none and makes no file.
#[tokio::test]
async fn test_open_existing_with_the_app_dir_but_no_database_finds_none_and_makes_none() {
    let fs = Arc::new(Rooted::temp().unwrap());
    fs.create_dir_all(Path::new("/home/u/.ctxloom"), Mode::from_bits(0o755))
        .unwrap();
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    assert!(stores.open_existing().await.unwrap().is_none());
    assert!(!fs.exists(Path::new(DB)).unwrap());
}

/// When the app dir's path is a plain file the store cannot be made, and open fails with the
/// create-dir error naming that path.
#[tokio::test]
async fn test_a_home_whose_app_dir_is_a_file_cannot_hold_a_store() {
    let fs = Arc::new(Rooted::temp().unwrap());
    fs.create_dir_all(Path::new("/home/u"), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        Path::new("/home/u/.ctxloom"),
        b"a file",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    let stores = Stores::new(fs, at("/home/u/.ctxloom"));
    let Err(StoreOpenError::Open(error @ OpenError::CreateDir { .. })) = stores.open().await else {
        panic!("the directory cannot be made");
    };
    let OpenError::CreateDir { path, .. } = &error else {
        unreachable!()
    };
    assert_eq!(*path, at("/home/u/.ctxloom"));
    assert_eq!(error.code(), "sqlite-store-opener-create-dir");
}

/// The ProjectStores port ignores the project's own store field and always uses the one
/// ctxloom.db under the home.
#[tokio::test]
async fn test_the_port_places_the_store_under_the_home_not_by_the_projects_store_field() {
    // `Project.store` (taskloom's state.db) is ignored: ours is the one ctxloom.db
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    let mut elsewhere = project("p");
    elsewhere.store = std::path::PathBuf::from("/elsewhere/state.db");
    ProjectStores::open(&mut stores, &elsewhere).await.unwrap();
    stores.close().await.unwrap();
    assert!(fs.exists(Path::new(DB)).unwrap());
    assert!(!fs.exists(Path::new("/elsewhere")).unwrap());
}

/// A project id that is empty, absolute, relative or holds a separator or NUL names no path and
/// is refused with its own coded diagnostic.
#[test]
fn test_an_unsafe_project_id_is_refused_with_a_coded_diagnostic() {
    let stores = Stores::new(Arc::new(Rooted::temp().unwrap()), at("/h/.ctxloom"));
    let absolute = at("/etc");
    let cases = [
        ("", "project-dir-id-empty"),
        (absolute.as_str(), "project-dir-id-absolute"),
        ("../x", "project-dir-id-separator"),
        ("a/b", "project-dir-id-separator"),
        ("..", "project-dir-id-relative"),
        ("a\0b", "project-dir-id-nul"),
    ];
    for (id, code) in cases {
        let error = stores.check_project(id).expect_err(id);
        assert_eq!(error.code(), code, "{id:?}");
        assert!(matches!(error, StoreOpenError::UnsafeProject(_)), "{id:?}");
    }
}

/// The ProjectStores port refuses an unsafe project id for both write and read, touching
/// nothing.
#[tokio::test]
async fn test_the_port_refuses_an_unsafe_project_id_too() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/h/.ctxloom"));
    assert!(ProjectStores::open(&mut stores, &project("a/b"))
        .await
        .is_err());
    assert!(ProjectStores::open_existing(&mut stores, &project("a/b"))
        .await
        .is_err());
    assert!(!fs.exists(Path::new("/h")).unwrap());
}

// ------------------------------------------------ a store from before the embedded store
//
// D7 (the extraction plan): ctxloom inherits the opener's refusal: an earlier
// event store's file at `ctxloom.db` is refused, naming the backup to move it
// to, and left exactly as it was.

/// An earlier event store's file: one stream of two events under its rules,
/// its ledger only its first migration. Frozen in testdata.
const PRE_EMBEDDED: &[u8] = include_bytes!("../testdata/pre-embedded.db");

const DB_DIR: &str = "/home/u/.ctxloom";

fn earlier_store(fs: &Rooted) -> Vec<u8> {
    fs.create_dir_all(Path::new(DB_DIR), Mode::from_bits(0o755))
        .unwrap();
    let db = Path::new(DB);
    fs.write_atomic(
        db,
        PRE_EMBEDDED,
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    fs.read(db).unwrap()
}

fn refusal_args(error: &dyn Diagnostic) -> Vec<(String, String)> {
    assert_eq!(error.code(), "sqlite-store-opener-predates-embedded");
    error
        .args()
        .into_iter()
        .map(|(name, arg)| match arg {
            coded_diagnostic::Arg::Str(text) => (name.to_string(), text),
            other => panic!("{name}: {other:?}"),
        })
        .collect()
}

/// An earlier event store's file at ctxloom.db is refused for write and read, naming the backup
/// to move it to, and is left byte for byte as it was.
#[tokio::test]
async fn test_a_store_that_predates_the_embedded_store_is_refused_to_write_and_to_read_and_left_as_it_was(
) {
    let fs = Arc::new(Rooted::temp().unwrap());
    let before = earlier_store(&fs);
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    let expected = vec![
        ("path".to_string(), at(DB)),
        ("backup".to_string(), format!("{}.pre-embedded", at(DB))),
    ];
    let error = stores.open().await.err().expect("refused");
    assert_eq!(refusal_args(&error), expected, "to write");
    let error = stores.open_existing().await.err().expect("refused");
    let StoreError::Unavailable { cause, .. } = error else {
        panic!("not Unavailable: {error:?}");
    };
    assert_eq!(cause.code, "sqlite-store-opener-predates-embedded");
    assert_eq!(
        cause.args,
        [
            ("path", PortArg::Str(expected[0].1.clone())),
            ("backup", PortArg::Str(expected[1].1.clone())),
        ],
        "to read"
    );
    assert_eq!(
        fs.read(Path::new(DB)).unwrap(),
        before,
        "the file as it was: not migrated"
    );
}

/// The port refuses an earlier event store's file as unavailable, for both write and read, and
/// holds nothing open.
#[tokio::test]
async fn test_the_port_refuses_a_store_that_predates_the_embedded_store_and_holds_nothing() {
    let fs = Arc::new(Rooted::temp().unwrap());
    earlier_store(&fs);
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    let wanted = project("jolly-mute-magma");
    let error = ProjectStores::open(&mut stores, &wanted)
        .await
        .err()
        .expect("refused to write");
    let StoreError::Unavailable { cause, .. } = &error else {
        panic!("not Unavailable: {error:?}");
    };
    assert_eq!(cause.code, "sqlite-store-opener-predates-embedded");
    let error = ProjectStores::open_existing(&mut stores, &wanted)
        .await
        .err()
        .expect("refused to read");
    let StoreError::Unavailable { cause, .. } = &error else {
        panic!("not Unavailable: {error:?}");
    };
    assert_eq!(cause.code, "sqlite-store-opener-predates-embedded");
}

// ------------------------------------------------ closed, not dropped (ruling 131)
//
// A store's last close checkpoints its log into the file and removes the log
// and its index. Dropped, a store is closed on the driver's thread whenever
// that runs, which a process that exits first never lets it do; closed, it is
// over when the close returns.

/// What is beside the one database: its log and its index, where left.
fn beside(fs: &Rooted) -> Vec<&'static str> {
    let dir = Path::new(DB_DIR);
    ["ctxloom.db-wal", "ctxloom.db-shm"]
        .into_iter()
        .filter(|name| fs.exists(&dir.join(name)).unwrap())
        .collect()
}

/// A closed store checkpoints its log into the file and leaves no log or index beside it, so it
/// reopens as a whole store, and closing again is a no-op.
#[tokio::test]
async fn test_a_closed_store_leaves_nothing_beside_its_file_and_reopens_whole() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    // Opened to write: made and migrated, the migrations' commits in the log.
    ProjectStores::open(&mut stores, &project("p"))
        .await
        .unwrap();
    stores.close().await.unwrap();
    assert_eq!(beside(&fs), Vec::<&str>::new(), "closed: nothing beside");
    // What was written is in the file: it opens, read-only, as a store.
    let reopened = Stores::new(fs.clone(), at("/home/u/.ctxloom"))
        .open_existing()
        .await
        .unwrap()
        .expect("the file is a store");
    reopened.close().await.unwrap();
    // Closing what holds nothing is nothing.
    stores.close().await.unwrap();
}

/// A second project's open is served by the store already held, not by reopening the file.
#[tokio::test]
async fn test_another_project_s_open_reuses_the_one_store_held() {
    if !unlinks_open_files() {
        return;
    }
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("a"))
        .await
        .unwrap();
    fs.remove_file(Path::new(DB)).unwrap();
    ProjectStores::open(&mut stores, &project("b"))
        .await
        .unwrap();
    assert!(
        !fs.exists(Path::new(DB)).unwrap(),
        "reused: not reopened, so no file was made again"
    );
    stores.close().await.unwrap();
}

/// A read-held store is closed before it is reopened to write, so the final close leaves no log
/// behind and a read-only store is replaced when a write asks.
#[tokio::test]
async fn test_a_store_held_to_read_is_closed_before_it_is_reopened_to_write() {
    let fs = Arc::new(Rooted::temp().unwrap());
    Stores::new(fs.clone(), at("/home/u/.ctxloom"))
        .open()
        .await
        .unwrap()
        .close()
        .await
        .unwrap();
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    assert!(ProjectStores::open_existing(&mut stores, &project("p"))
        .await
        .unwrap()
        .is_some());
    ProjectStores::open(&mut stores, &project("p"))
        .await
        .unwrap();
    // The write's close is the file's last only if the read's was over
    // first: a read connection still open would keep the log.
    stores.close().await.unwrap();
    assert_eq!(beside(&fs), Vec::<&str>::new());
}

// ------------------------------------------------ a held store is reused, not reopened
//
// A second open is served by the held store: nothing is closed and nothing
// opened afresh. Seen from the file: once the database is unlinked under the
// held connection, a reuse leaves it gone (the connection keeps its inode),
// where a close and reopen would make the file again (to write) or find none
// (to read).

/// A second open to write for the same project reuses the held store: nothing is closed and
/// nothing reopened.
#[tokio::test]
async fn test_a_second_open_to_write_reuses_the_held_store() {
    if !unlinks_open_files() {
        return;
    }
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("p"))
        .await
        .unwrap();
    fs.remove_file(Path::new(DB)).unwrap();
    ProjectStores::open(&mut stores, &project("p"))
        .await
        .unwrap();
    assert!(
        !fs.exists(Path::new(DB)).unwrap(),
        "reused: not reopened, so no file was made again"
    );
    stores.close().await.unwrap();
}

/// A read after a write reuses the held store rather than reopening, which would find no file.
#[tokio::test]
async fn test_a_read_reuses_the_held_store() {
    if !unlinks_open_files() {
        return;
    }
    let fs = Arc::new(Rooted::temp().unwrap());
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("p"))
        .await
        .unwrap();
    fs.remove_file(Path::new(DB)).unwrap();
    assert!(
        ProjectStores::open_existing(&mut stores, &project("q"))
            .await
            .unwrap()
            .is_some(),
        "reused: a reopen would find no file"
    );
    stores.close().await.unwrap();
}

// ------------------------------------------------------- private to its owner
//
// The one store is its owner's alone (owner ruling 2026-11-12): its
// directory, ctxloom's home `<home>/.ctxloom`, 0700 and the file, `-wal`
// and `-shm` 0600, every transcript being in it (the opener's modes). An
// existing one open to others is made so on the store's next open, to write
// or to read. On Windows no mode is set (ruling M8: the profile's ACL holds
// it), so those assertions are a named SKIP.

/// Whether this host keeps mode bits; says the named SKIP when it does not.
fn modes_kept(test: &str) -> bool {
    if os::host().flavor() == os::Flavor::Windows {
        println!(
            "SKIP {test}: Windows keeps no mode bits; the profile's ACL holds the store (ruling M8)"
        );
        return false;
    }
    true
}

/// `path`'s permission bits.
fn mode(fs: &Rooted, path: &str) -> u32 {
    fs.metadata(Path::new(path))
        .unwrap()
        .mode
        .expect("a mode on unix")
        .bits()
}

/// A new store's directory is mode 0700 and its file 0600, because every transcript is in it.
#[tokio::test]
async fn test_a_new_store_s_home_directory_and_file_are_its_owners_alone() {
    let fs = Arc::new(Rooted::temp().unwrap());
    fs.create_dir_all(Path::new("/home/u"), Mode::DIR).unwrap();
    let mut stores = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    ProjectStores::open(&mut stores, &project("jolly-mute-magma"))
        .await
        .unwrap();
    stores.close().await.unwrap();
    if !modes_kept("test_a_new_store_s_home_directory_and_file_are_its_owners_alone") {
        return;
    }
    assert_eq!(
        mode(&fs, DB_DIR),
        0o700,
        "ctxloom's home, the store's directory"
    );
    assert_eq!(mode(&fs, DB), 0o600, "the store");
}

/// A home directory made open to others is tightened to 0700 when the store next opens to
/// write.
#[tokio::test]
async fn test_a_home_directory_open_to_others_is_made_its_owners_when_the_store_opens_to_write() {
    let fs = Arc::new(Rooted::temp().unwrap());
    // Made first by another writer, open to others.
    fs.create_dir_all(Path::new(DB_DIR), Mode::DIR).unwrap();
    Stores::new(fs.clone(), at("/home/u/.ctxloom"))
        .open()
        .await
        .unwrap()
        .close()
        .await
        .unwrap();
    if !modes_kept(
        "test_a_home_directory_open_to_others_is_made_its_owners_when_the_store_opens_to_write",
    ) {
        return;
    }
    assert_eq!(mode(&fs, DB_DIR), 0o700);
}

/// An existing store open to others is tightened to owner-only modes when it is next opened to
/// read.
#[tokio::test]
async fn test_an_existing_store_open_to_others_is_made_its_owners_when_it_is_read() {
    let fs = Arc::new(Rooted::temp().unwrap());
    Stores::new(fs.clone(), at("/home/u/.ctxloom"))
        .open()
        .await
        .unwrap()
        .close()
        .await
        .unwrap();
    fs.set_permissions(Path::new(DB_DIR), Mode::DIR).unwrap();
    fs.set_permissions(Path::new(DB), Mode::FILE).unwrap();
    let mut port = super::SqliteStores::new(fs.clone(), at("/home/u/.ctxloom"));
    let found = ProjectStores::open_existing(&mut port, &project("jolly-mute-magma"))
        .await
        .unwrap();
    assert!(found.is_some());
    port.close().await.unwrap();
    if !modes_kept("test_an_existing_store_open_to_others_is_made_its_owners_when_it_is_read") {
        return;
    }
    assert_eq!(mode(&fs, DB_DIR), 0o700, "ctxloom's home");
    assert_eq!(mode(&fs, DB), 0o600, "the store");
}

/// The diagnostic samples include this crate's own errors and the opener's, so the catalog test
/// renders each.
#[test]
fn test_the_samples_carry_this_crates_errors_and_the_openers() {
    let codes: Vec<String> = super::diagnostic_samples()
        .iter()
        .map(|sample| sample.code().to_string())
        .collect();
    for code in [
        "ctxloom-store-sqlite-project-dir-unmade",
        "sqlite-store-opener-predates-embedded",
    ] {
        assert!(codes.iter().any(|c| c == code), "{code}: {codes:?}");
    }
}

// ------------------------------------------------------- the store at rest

const WAL: &str = "/home/u/.ctxloom/ctxloom.db-wal";

/// A store is at rest once its log goes, even when another connection's late close removes it
/// after waiting.
#[test]
fn test_a_store_whose_log_goes_while_waited_for_is_at_rest() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    fs.create_dir_all(Path::new("/home/u/.ctxloom"), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        Path::new(WAL),
        b"",
        file_system::Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .unwrap();
    // Another connection's close, still on its driver's thread, takes the
    // log away a moment after the store's own close returned.
    let later = fs.clone();
    let closing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        later.remove_file(Path::new(WAL)).unwrap();
    });
    assert!(stores.at_rest(std::time::Duration::from_secs(30)));
    closing.join().unwrap();
}

/// A store whose log stays is not at rest, and the wait lasts the whole grace period.
#[test]
fn test_a_store_whose_log_stays_is_not_at_rest_after_the_grace() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    fs.create_dir_all(Path::new("/home/u/.ctxloom"), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        Path::new(WAL),
        b"",
        file_system::Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .unwrap();
    let began = std::time::Instant::now();
    assert!(!stores.at_rest(std::time::Duration::from_millis(80)));
    assert!(began.elapsed() >= std::time::Duration::from_millis(80));
}

/// A store with no log is at rest immediately.
#[test]
fn test_a_store_with_no_log_is_at_rest_at_once() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs, at("/home/u/.ctxloom"));
    assert!(stores.at_rest(std::time::Duration::ZERO));
}

/// When another connection keeps the log, the explanation says it is still there because of
/// that connection and describes the log.
#[tokio::test]
async fn test_a_log_kept_by_another_open_connection_is_explained() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    let writer = stores.open().await.unwrap();
    let other = stores.open().await.unwrap();
    let wal = Path::new("/home/u/.ctxloom/ctxloom.db-wal");
    assert!(
        fs.exists(wal).unwrap(),
        "a store in WAL has its log while open"
    );
    writer.close().await.unwrap();
    let lines = stores.why_not_at_rest().await;
    assert!(
        lines.iter().any(|l| l.contains("still there") && l.contains("another connection")),
        "a fresh connection's last close cannot take the log while another holds the file: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("the log is ")),
        "{lines:?}"
    );
    other.close().await.unwrap();
}

/// A log nothing holds is taken away by the explaining close, and the store is then at rest.
#[tokio::test]
async fn test_a_log_nothing_holds_is_taken_away_by_the_explaining_close() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    // The store dropped, not closed: its connection closes on a driver
    // thread, the log possibly still there when the look is made.
    drop(stores.open().await.unwrap());
    let lines = stores.why_not_at_rest().await;
    assert!(
        lines
            .iter()
            .any(|l| l.contains("took the log away") || l.contains("still there")),
        "{lines:?}"
    );
    assert!(stores.at_rest(std::time::Duration::from_secs(10)));
}

/// The open-connections report names this process while the store is open and says no process
/// once it is closed (Linux only, from /proc).
#[tokio::test]
async fn test_open_connections_name_the_process_holding_the_file() {
    if !Path::new("/proc/self/fd").exists() {
        eprintln!("SKIP: /proc is not here");
        return;
    }
    let home = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "ctxloom-conn-{}-{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&home).unwrap();
    let fs = Arc::new(Rooted::new(Path::new("/"), Path::new("/")).unwrap());
    let stores = Stores::new(fs, home.clone());
    let store = stores.open().await.unwrap();
    let said = stores.open_connections();
    assert!(
        said.starts_with(&format!(
            "open to the file: pid {} holds ",
            std::process::id()
        )) || said.contains(&format!("pid {} holds ", std::process::id())),
        "{said}"
    );
    store.close().await.unwrap();
    assert_eq!(stores.open_connections(), "no process has the file open");
    std::fs::remove_dir_all(&home).unwrap();
}

/// For a closed store the not-at-rest explanation gives the log's size, the connections, and
/// that a fresh connection took the log away.
#[tokio::test]
async fn test_why_not_at_rest_says_a_fresh_connection_took_the_log_away() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs, at("/home/u/.ctxloom"));
    stores.open().await.unwrap().close().await.unwrap();
    let lines = stores.why_not_at_rest().await;
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("the log is "), "{lines:?}");
    assert!(
        lines[1].contains("connections") || lines[1].contains("file"),
        "{lines:?}"
    );
    assert!(lines[2].contains("took the log away"), "{lines:?}");
}

/// A checkpoint attempt on a file that cannot be opened is an error naming the open.
#[tokio::test]
async fn test_a_checkpoint_attempt_on_a_file_that_cannot_open_is_an_error() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let stores = Stores::new(fs.clone(), at("/home/u/.ctxloom"));
    fs.create_dir_all(&stores.path(), os::Mode::from_bits(0o700))
        .unwrap();
    let said = stores.checkpoint_attempt().await.unwrap_err();
    assert!(said.starts_with("open: "), "{said}");
}

/// Directories named as a registry that renamed `old` to `new` names them.
struct Renamed;

impl session_ports::ProjectDirs for Renamed {
    fn dir_of(&self, project_id: &str) -> String {
        match project_id {
            "old-moved-id" => "new-harp-name".to_string(),
            other => other.to_string(),
        }
    }
}

/// One project has one id: a project whose directory moved to its harp is listed there, and its
/// old directory is never made again.
#[test]
fn test_listing_a_moved_project_never_remakes_its_old_directory() {
    let fs: Arc<dyn Fs> = Arc::new(Rooted::temp().unwrap());
    let home = at("/home/u/.ctxloom");
    let stores = Stores::new(Arc::clone(&fs), home.as_str()).with_dirs(Arc::new(Renamed));
    stores.list_project("old-moved-id").unwrap();
    let projects = Path::new(&home).join("projects");
    assert!(!fs.exists(&projects.join("old-moved-id")).unwrap());
    assert!(fs.exists(&projects.join("new-harp-name")).unwrap());
    stores.list_project("never-moved-id").unwrap();
    assert!(fs.exists(&projects.join("never-moved-id")).unwrap());
}
