//! The hidden verb `ctxloom store judge`: whether THIS build can open the store under the home,
//! asked without opening it, changing it or starting a daemon (the install asks it before it moves
//! a store of the previous generation aside). It says one word on stdout: `absent` (no store),
//! `current` (this build opens it) or `previous <level>` (an earlier generation wrote it, at that
//! migration level, and this build refuses it). Like `store export` it is no command of the
//! command line's.

use std::path::{Path, PathBuf};

use super::Env;
use crate::tests::files;

const CURRENT: &[u8] = include_bytes!("../fixtures/store/ctxloom-current.db");
const OLD_DB: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db");
const OLD_WAL: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db-wal");
const OLD_SHM: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db-shm");

/// `.ctxloom` of `home`, holding the previous generation's store with a live log: committed rows
/// the main file does not hold yet.
fn planted_old(env: &Env) -> PathBuf {
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), OLD_DB);
    files::put(dir.join("ctxloom.db-wal"), OLD_WAL);
    files::put(dir.join("ctxloom.db-shm"), OLD_SHM);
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

/// The verb is no command of the command line's: the help does not name it.
#[test]
fn test_the_store_judge_verb_is_hidden_from_the_help() {
    let env = Env::new();
    for args in [&["--help"][..], &["help"][..]] {
        let ran = env.run(args);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert!(!said.contains("store judge"), "{args:?}: {said}");
    }
}

/// A store this build opens is `current`; nothing is made beside it and it is the bytes it was.
#[test]
fn test_a_current_store_is_judged_current_and_nothing_is_made() {
    let env = Env::new();
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), CURRENT);
    let before = names(&dir);
    let ran = env.run(&["store", "judge"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "current");
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), CURRENT);
    assert_eq!(names(&dir), before, "nothing is made");
}

/// Where there is no store it is `absent`, and nothing is made, not even the home.
#[test]
fn test_no_store_is_judged_absent_and_nothing_is_made() {
    let env = Env::new();
    let ran = env.run(&["store", "judge"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "absent");
    assert!(!files::exists(env.home().join(".ctxloom")));
}

/// The previous generation's store, its live log holding rows the main file lacks, is judged
/// `previous` with its level; the main file, the log and the shared memory are the bytes they were
/// (a probe that opened the store would checkpoint the log into the main file) and nothing is
/// made beside them.
#[test]
fn test_an_old_store_with_a_live_log_is_judged_previous_and_left_byte_identical() {
    let env = Env::new();
    let dir = planted_old(&env);
    let before = names(&dir);
    let ran = env.run(&["store", "judge"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "previous 7");
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), OLD_DB);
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

/// The verb starts no daemon: after judging, there is no `daemon` directory under the home.
#[test]
fn test_judging_starts_no_daemon() {
    let env = Env::new();
    let dir = planted_old(&env);
    let ran = env.run(&["store", "judge"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert!(!files::exists(dir.join("daemon")));
}
