//! A store written by the previous generation (angzarr's migrations 1 to 7,
//! frozen as `fixtures/store/ctxloom-migration-7.db`: one session minted by
//! `ctxloom test seed-session --transcript`, six events on four streams) is
//! carried to this generation and read back whole. The previous build's own
//! `ctxloom store export` made the export beside it (frozen as
//! `ctxloom-migration-7.export.jsonl`, planted with the store); this build
//! rewrites it, imports it into a fresh store, and keeps the old store as
//! `ctxloom.db.pre-7-<stamp>`. The text below was written when the build that
//! carries 8 migrated the store in place, and the record and the backups are
//! what it holds still. Migration 0008 only adds: a partial index on the
//! edition streams' rows, the `outbox_edition_streams` table with its
//! trigger, and a backfill of it from the pending outbox; it rewrites no
//! event row. `fixtures/store/ctxloom-migration-7.record.json` is what
//! `ctxloom test record` printed of that store before the migration, but for
//! the session's `SessionMinted` workspace: the record is the stored payload
//! as held (the store holds it without a workspace axis), shown as the empty
//! text the field now is rather than the absent value it was.

use std::path::{Path, PathBuf};

use super::{parse_one, Env};
use crate::tests::files;

const STORE: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7.db");
const RECORD: &str = include_str!("../fixtures/store/ctxloom-migration-7.record.json");
const EXPORT: &str = include_str!("../fixtures/store/ctxloom-migration-7.export.jsonl");

/// `.ctxloom` of `home`, holding the frozen store as `ctxloom.db` and the previous build's export
/// of it beside it.
fn planted(env: &Env) -> PathBuf {
    let dir = planted_without_export(env);
    files::put(dir.join("ctxloom.db.export.jsonl"), EXPORT);
    dir
}

/// The same, with no export: the previous build never ran `ctxloom store export`.
fn planted_without_export(env: &Env) -> PathBuf {
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), STORE);
    dir
}

/// The backups taken beside the store: `ctxloom.db.pre-<level>-<stamp>`.
fn backups(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = files::children(dir)
        .into_iter()
        .filter_map(|path| path.file_name()?.to_str().map(str::to_string))
        .filter(|name| name.starts_with("ctxloom.db.pre-"))
        .collect();
    found.sort();
    found
}

/// A store at migration 7 is backed up once before migrating to 8, and every stream and event it held reads back unchanged.
#[test]
fn test_a_store_of_migration_7_is_backed_up_and_reads_back_its_events_after_migrating_to_8() {
    let env = Env::new();
    let dir = planted(&env);
    let ran = env.run(&["test", "record", "--format", "json"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(
        ran.json(),
        parse_one(RECORD),
        "every stream and event the store held, as it held them"
    );
    let backed_up = backups(&dir);
    assert_eq!(backed_up.len(), 1, "one backup, of level 7: {backed_up:?}");
    assert!(
        backed_up[0].starts_with("ctxloom.db.pre-7-"),
        "{backed_up:?}"
    );
    assert!(
        !files::read_bytes(dir.join(&backed_up[0]))
            .unwrap()
            .is_empty(),
        "the backup holds the store"
    );
}

/// Opening an already migrated store neither backs it up again nor changes what it reads back.
#[test]
fn test_a_migrated_store_is_not_backed_up_or_changed_again() {
    let env = Env::new();
    let dir = planted(&env);
    let first = env.run(&["test", "record", "--format", "json"]);
    assert_eq!(first.code, 0, "{}", first.said());
    let again = env.run(&["test", "record", "--format", "json"]);
    assert_eq!(again.code, 0, "{}", again.said());
    assert_eq!(again.json(), first.json());
    assert_eq!(backups(&dir).len(), 1, "migrated once, so backed up once");
}

/// An old store with no export beside it is refused at its first use, with the code that names the
/// step (run `ctxloom store export` with the previous build first), and the store is the bytes it
/// was, with nothing made beside it.
#[test]
fn test_an_old_store_without_its_export_is_refused_and_left_byte_identical() {
    let env = Env::new();
    let dir = planted_without_export(&env);
    let before = files::children(&dir);
    let ran = env.run(&["test", "record", "--format", "json"]);
    assert_ne!(ran.code, 0, "{}", ran.said());
    assert!(
        ran.said().contains("ctxloom-store-sqlite-carry-no-export"),
        "{}",
        ran.said()
    );
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), STORE);
    assert_eq!(files::children(&dir), before, "nothing is made");
    assert!(backups(&dir).is_empty(), "nothing is backed up");
}
