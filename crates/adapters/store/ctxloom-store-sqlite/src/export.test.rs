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

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use file_system::{CwdError, Entry, Meta, Open, Perms};
use os::Mode;
use std::fs::File;

const OLD: &[u8] = b"main without the row";
const FOLDED: &[u8] = b"main with the row";

/// A file system under a store that is still closing: its last connection folds the log's rows
/// into the main file and removes the log and shared memory. It does so at a chosen instant of
/// the copy, so the interleaving is forced and nothing waits for a race.
#[derive(Debug)]
struct Closing {
    inner: Arc<Rooted>,
    /// Where the main file is.
    main: PathBuf,
    /// The opening of the log, between the look at it and its copy, finds the store closing.
    at_open: AtomicUsize,
    /// The nth look at the log (the first is before anything is copied) finds the store
    /// closing, and the log gone.
    at_look: usize,
    /// How many looks at the log were made.
    looks: AtomicUsize,
    /// How many times the main file was opened to be copied.
    takes: AtomicUsize,
    /// Each look finds a store that has just started to be written again: its log is back.
    returns: bool,
}

impl Closing {
    fn new(inner: Arc<Rooted>, main: PathBuf) -> Closing {
        Closing {
            inner,
            main,
            at_open: AtomicUsize::new(0),
            at_look: 0,
            looks: AtomicUsize::new(0),
            takes: AtomicUsize::new(0),
            returns: false,
        }
    }

    fn side(&self, suffix: &str) -> PathBuf {
        super::suffixed(&self.main, suffix)
    }

    /// The close: the main file now holds the row, and the log and shared memory are gone.
    fn close(&self) {
        let exact = Perms::Exact(Mode::PRIVATE_FILE);
        self.inner.write_atomic(&self.main, FOLDED, exact).unwrap();
        for suffix in ["-wal", "-shm"] {
            let _ = self.inner.remove_file(&self.side(suffix));
        }
    }

    /// The store is being written: it has a log and shared memory, and the old main file.
    fn reopen(&self) {
        let exact = Perms::Exact(Mode::PRIVATE_FILE);
        self.inner.write_atomic(&self.main, OLD, exact).unwrap();
        for suffix in ["-wal", "-shm"] {
            self.inner
                .write_atomic(&self.side(suffix), b"the row", exact)
                .unwrap();
        }
    }
}

impl Fs for Closing {
    fn cwd(&self) -> Result<&Path, CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.inner.read_to_string(path)
    }
    fn write_atomic(&self, path: &Path, bytes: &[u8], perms: Perms) -> io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: Open) -> io::Result<File> {
        if how == Open::Read && path == self.main {
            self.takes.fetch_add(1, Ordering::SeqCst);
        }
        let armed = self.at_open.load(Ordering::SeqCst);
        if how == Open::Read && path == self.side("-wal") && armed > 0 {
            if !self.returns {
                self.at_open.store(armed - 1, Ordering::SeqCst);
            }
            self.close();
        }
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: Mode) -> io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: Mode) -> io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> io::Result<Vec<Entry>> {
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> io::Result<Meta> {
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> io::Result<Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> io::Result<bool> {
        if path == self.side("-wal") {
            let look = self.looks.fetch_add(1, Ordering::SeqCst) + 1;
            if self.returns {
                self.reopen();
            }
            if look == self.at_look {
                self.close();
            }
        }
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &File, path: &Path) -> io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

/// A store as it is while its last connection is closing: the log and shared memory beside the
/// main file, which lacks what the log holds. The copy is made by `Stores` over `closing`.
fn closing_store(set: impl FnOnce(&mut Closing)) -> (Arc<Closing>, Stores, PathBuf) {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let main = PathBuf::from(at(DB));
    rooted
        .create_dir_all(main.parent().unwrap(), Mode::from_bits(0o700))
        .unwrap();
    let mut closing = Closing::new(rooted, main.clone());
    closing.reopen();
    set(&mut closing);
    let closing = Arc::new(closing);
    let stores = Stores::new(closing.clone(), at(HOME));
    let copy = main.parent().unwrap().join("copy.db");
    (closing, stores, copy)
}

/// A log that goes away between the look at it and its copy (the store's last connection closed
/// and folded it into the main file, which was copied before) fails nothing, and the copy is
/// taken again whole: it holds the row, which a copy of the old main file would lack.
#[test]
fn test_a_log_removed_between_the_look_and_the_copy_is_retaken_whole() {
    let (closing, stores, copy) = closing_store(|c| c.at_open = AtomicUsize::new(1));
    stores.copy_of_store(&closing.main, &copy).unwrap();
    assert_eq!(closing.inner.read(&copy).unwrap(), FOLDED);
    assert_eq!(closing.takes.load(Ordering::SeqCst), 2);
    assert!(!closing
        .inner
        .exists(&super::suffixed(&copy, "-wal"))
        .unwrap());
}

/// A log gone by the time the copy is done, though it was there at the look and was copied, is
/// the same close: the main file copied first lacks the row, so the copy is taken again.
#[test]
fn test_a_log_gone_once_the_copy_is_done_is_retaken_whole() {
    let (closing, stores, copy) = closing_store(|c| c.at_look = 2);
    stores.copy_of_store(&closing.main, &copy).unwrap();
    assert_eq!(closing.inner.read(&copy).unwrap(), FOLDED);
    assert_eq!(closing.takes.load(Ordering::SeqCst), 2);
}

/// A store whose files keep vanishing is retaken a small bounded number of times, then the
/// error stands; it never yields a copy.
#[test]
fn test_a_log_that_keeps_vanishing_fails_after_a_bounded_number_of_copies() {
    let (closing, stores, copy) = closing_store(|c| {
        c.at_open = AtomicUsize::new(1);
        c.returns = true;
    });
    let error = stores.copy_of_store(&closing.main, &copy).unwrap_err();
    assert!(matches!(error, ExportError::Copy { .. }), "{error:?}");
    assert_eq!(closing.takes.load(Ordering::SeqCst), 4);
}

/// Any other failure of the copy fails at once, with no retake.
#[test]
fn test_a_copy_that_fails_otherwise_fails_at_once() {
    let (closing, stores, copy) = closing_store(|_| {});
    closing
        .inner
        .write_atomic(&copy, b"in the way", Perms::Exact(Mode::PRIVATE_FILE))
        .unwrap();
    let error = stores.copy_of_store(&closing.main, &copy).unwrap_err();
    assert!(matches!(error, ExportError::Copy { .. }), "{error:?}");
    assert_eq!(closing.takes.load(Ordering::SeqCst), 1);
}
