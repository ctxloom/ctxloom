//! The hidden verb `ctxloom store export [<out.jsonl>]`: the store's rows as JSONL, written by
//! this build's angzarr for the next generation's build to import. It is hidden from the help,
//! never changes the store, and never writes over a file. It exports a store of THIS generation
//! (`fixtures/store/ctxloom-current.db`, made by `ctxloom test seed-session amber-swift-owl
//! --transcript` under a temporary home, then `ctxloom daemon stop`) to the checked-in
//! `ctxloom-current.export.jsonl`, which the verb made. A store of the previous generation
//! (`ctxloom-migration-7.db`) this build cannot open, so it refuses it, naming the previous
//! build; that store's own export (`ctxloom-migration-7.export.jsonl`, made by the previous
//! build's verb) is the seed the carry's tests put beside it.

use std::path::{Path, PathBuf};

use super::Env;
use crate::tests::files;

const STORE: &[u8] = include_bytes!("../fixtures/store/ctxloom-current.db");
const EXPORT: &str = include_str!("../fixtures/store/ctxloom-current.export.jsonl");
const OLD_STORE: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7.db");
const OLD_WAL: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7.db-wal");
const OLD_SHM: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7.db-shm");

/// `.ctxloom` of `home`, holding a frozen store as `ctxloom.db` with its log and shared memory.
fn planted_as(env: &Env, store: &[u8], wal: &[u8], shm: &[u8]) -> PathBuf {
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), store);
    files::put(dir.join("ctxloom.db-wal"), wal);
    files::put(dir.join("ctxloom.db-shm"), shm);
    dir
}

/// The frozen store of this generation: closed cleanly, so no log or shared memory beside it.
fn planted(env: &Env) -> PathBuf {
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), STORE);
    dir
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = files::children(dir)
        .into_iter()
        .filter_map(|path| path.file_name()?.to_str().map(str::to_string))
        .collect();
    found.sort();
    found
}

/// The verb is no command of the command line's: neither the help nor the verb list names it.
#[test]
fn test_the_store_export_verb_is_hidden_from_the_help() {
    let env = Env::new();
    for args in [&["--help"][..], &["help"][..]] {
        let ran = env.run(args);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert!(!said.contains("store export"), "{args:?}: {said}");
        assert!(
            !said
                .lines()
                .any(|line| line.trim_start().starts_with("store ")),
            "{args:?}: {said}"
        );
    }
}

/// The export is written beside the store under its fixed name, the frozen store exports to the
/// checked-in export, and the store is the bytes it was, with nothing made beside it but the
/// export.
#[test]
fn test_the_export_is_written_beside_the_store_and_the_source_is_unchanged() {
    let env = Env::new();
    let dir = planted(&env);
    let before = names(&dir);
    let ran = env.run(&["store", "export"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let export = dir.join("ctxloom.db.export.jsonl");
    assert_eq!(
        files::read_bytes(&export).unwrap(),
        EXPORT.as_bytes(),
        "the frozen store's export, as checked in"
    );
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), STORE);
    let mut expected = before;
    expected.push("ctxloom.db.export.jsonl".to_string());
    expected.sort();
    assert_eq!(names(&dir), expected, "only the export is new");
}

/// A target that is there is refused, said as a failure, and left as it was; so is the default
/// name when it is taken.
#[test]
fn test_an_existing_target_is_refused_and_left_as_it_was() {
    let env = Env::new();
    let dir = planted(&env);
    let named = env.home().join("mine.jsonl");
    files::put(&named, b"mine");
    let ran = env.run(&["store", "export", named.to_str().unwrap()]);
    assert_ne!(ran.code, 0, "{}", ran.said());
    assert_eq!(files::read_bytes(&named).unwrap(), b"mine");
    let first = env.run(&["store", "export"]);
    assert_eq!(first.code, 0, "{}", first.said());
    let taken = files::read_bytes(dir.join("ctxloom.db.export.jsonl")).unwrap();
    let again = env.run(&["store", "export"]);
    assert_ne!(again.code, 0, "{}", again.said());
    assert!(
        again.stderr.contains("ctxloom.db.export.jsonl"),
        "it names the file: {}",
        again.stderr
    );
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db.export.jsonl")).unwrap(),
        taken
    );
}

/// Where there is no store there is nothing to export: it is said, and nothing is made.
#[test]
fn test_no_store_is_refused_and_nothing_is_made() {
    let env = Env::new();
    let ran = env.run(&["store", "export"]);
    assert_ne!(ran.code, 0, "{}", ran.said());
    assert!(
        !files::exists(env.home().join(".ctxloom")),
        "{}",
        ran.said()
    );
}

/// A store the previous generation wrote cannot be opened by this build, so it is not exported by
/// it: the refusal names the previous build, the db, its log and its shared memory are the bytes
/// they were, and nothing is made beside them.
#[test]
fn test_an_old_store_is_refused_naming_the_previous_build() {
    let env = Env::new();
    let dir = planted_as(&env, OLD_STORE, OLD_WAL, OLD_SHM);
    let before = names(&dir);
    let ran = env.run(&["store", "export"]);
    assert_ne!(ran.code, 0, "{}", ran.said());
    assert!(
        ran.stderr.contains("previous ctxloom build"),
        "it names the step: {}",
        ran.stderr
    );
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db")).unwrap(),
        OLD_STORE
    );
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db-wal")).unwrap(),
        OLD_WAL
    );
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db-shm")).unwrap(),
        OLD_SHM
    );
    assert_eq!(names(&dir), before, "nothing is made");
}
