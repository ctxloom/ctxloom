//! The install's one-time move of an old-generation store (`scripts/store-move-once.py`, run by
//! `just install` with the daemon stopped and before the new one starts), on real files: the
//! previous generation's store with a live log, the frozen store of this generation, and the
//! failures that must leave the old store where it was. The judgment is the binary's own
//! (`ctxloom store judge`); the script moves by rename and never reads a store itself.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{Env, Ran};
use crate::tests::files;

const CURRENT: &[u8] = include_bytes!("../fixtures/store/ctxloom-current.db");
const OLD_DB: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db");
const OLD_WAL: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db-wal");
const OLD_SHM: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7-live.db-shm");

/// The stamp every run is given, so the moved-aside name is known.
const STAMP: &str = "20261223-101500";
const ASIDE: &str = "old-store-20261223-101500";
/// The row only the old store's log holds.
const MARKER: &str = "install-old-store-live-wal";

fn script() -> PathBuf {
    crate::tests::repo_root().join("scripts/store-move-once.py")
}

/// `<home>/.ctxloom` of `env`.
fn data(env: &Env) -> PathBuf {
    env.home().join(".ctxloom")
}

/// The previous generation's store with its live log, a hold, and what must stay where it is.
fn planted_old(env: &Env) -> PathBuf {
    let dir = data(env);
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), OLD_DB);
    files::put(dir.join("ctxloom.db-wal"), OLD_WAL);
    files::put(dir.join("ctxloom.db-shm"), OLD_SHM);
    files::mkdirs(dir.join("held"));
    files::put(dir.join("held/abc.held"), b"a held fact");
    stays(&dir);
    dir
}

/// What an install leaves alone: the registry, config, a session's directory with its transcript,
/// the daemon's read models.
const STAY: [(&str, &str); 4] = [
    ("projects/index.yaml", "schema_version: 2\nprojects: []\n"),
    ("config.yaml", "config: {}\n"),
    ("projects/p/sessions/s/transcript.jsonl", "{\"a\":1}\n"),
    ("projections/trust-index.db", "a read model"),
];

fn stays(dir: &Path) {
    for (name, text) in STAY {
        let path = dir.join(name);
        files::mkdirs(path.parent().unwrap());
        files::put(path, text);
    }
}

fn assert_stays(dir: &Path) {
    for (name, text) in STAY {
        assert_eq!(
            files::read_bytes(dir.join(name)).unwrap(),
            text.as_bytes(),
            "{name} stays"
        );
    }
}

/// The names under `dir`, recursively, sorted.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for path in files::children(dir) {
            out.push(path.strip_prefix(base).unwrap().display().to_string());
            if files::is_dir(&path) {
                walk(&path, base, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn step_with(env: &Env, extra: &[&str]) -> Ran {
    let mut command = Command::new(script());
    command
        .args(extra)
        .arg(crate::tests::binary())
        .arg(data(env))
        .env_clear()
        .env("HOME", env.home())
        .env("TMPDIR", crate::tests::temp_root())
        .env(crate::tests::LIFELINE, crate::tests::lifeline())
        .current_dir(env.home());
    for name in ["PATH", "SystemRoot"] {
        if let Some(value) = crate::tests::host_var(name) {
            command.env(name, value);
        }
    }
    Ran::of(command.output().expect("the step runs"))
}

/// The step as the recipe calls it (a stamp only so the test knows the name).
fn step(env: &Env) -> Ran {
    step_with(env, &["--stamp", STAMP])
}

/// What the binary says of the store under the home.
fn judged(env: &Env) -> String {
    let ran = env.run(&["store", "judge"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    ran.stdout.trim().to_string()
}

/// Whether the committed row only the log holds is read from the store at `dir`, through a copy
/// (reading a log makes files beside it).
fn marker_visible(env: &Env, dir: &Path) -> bool {
    let copy = env.home().join("read-copy");
    files::mkdirs(&copy);
    for name in ["ctxloom.db", "ctxloom.db-wal", "ctxloom.db-shm"] {
        if let Ok(bytes) = files::read_bytes(dir.join(name)) {
            files::put(copy.join(name), bytes);
        }
    }
    let ran = Command::new("python3")
        .args(["-I", "-c"])
        .arg(
            "import sqlite3,sys\n\
             c=sqlite3.connect(sys.argv[1])\n\
             print(c.execute('select count(*) from backfills where name=?',(sys.argv[2],)).fetchone()[0])",
        )
        .arg(copy.join("ctxloom.db"))
        .arg(MARKER)
        .output()
        .expect("python3 runs");
    files::remove_tree(&copy);
    String::from_utf8_lossy(&ran.stdout).trim() == "1"
}

/// The planted old store as it lies: db, log and shared memory, byte for byte.
fn assert_old_in(dir: &Path) {
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), OLD_DB);
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db-wal")).unwrap(),
        OLD_WAL
    );
    assert_eq!(
        files::read_bytes(dir.join("ctxloom.db-shm")).unwrap(),
        OLD_SHM
    );
}

/// The old store's db, log and shared memory go together, with its holds, into one dated
/// directory beside it, every byte as it was; the row only the log held is still readable there;
/// one line says what moved, where, its size and the command that puts it back; what is not the
/// store's stays.
#[test]
fn test_an_old_store_moves_with_its_log_and_holds_to_one_dated_directory() {
    let env = Env::new();
    let dir = planted_old(&env);
    assert!(marker_visible(&env, &dir), "the fixture holds the row");
    let ran = step(&env);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stderr, "");
    let said = ran.stdout.trim_end();
    assert_eq!(said.lines().count(), 1, "one line: {said}");
    for part in [
        "ok   old store moved aside",
        "ctxloom.db, ctxloom.db-wal, ctxloom.db-shm, held/",
        "KiB",
        ASIDE,
        "mv -n ",
    ] {
        assert!(said.contains(part), "{part} in: {said}");
    }
    for name in ["ctxloom.db", "ctxloom.db-wal", "ctxloom.db-shm", "held"] {
        assert!(
            !files::exists(dir.join(name)),
            "{name} is gone from the home"
        );
    }
    let aside = dir.join(ASIDE);
    assert_old_in(&aside);
    assert_eq!(
        files::read_bytes(aside.join("held/abc.held")).unwrap(),
        b"a held fact"
    );
    assert!(
        marker_visible(&env, &aside),
        "the log's committed row survived"
    );
    assert_stays(&dir);
}

/// Going back: the printed command, run with the daemon stopped, puts the old store where it was,
/// byte for byte, and the build judges it previous again.
#[test]
fn test_the_printed_command_puts_the_old_store_back() {
    let env = Env::new();
    let dir = planted_old(&env);
    let ran = step(&env);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let command = &ran.stdout[ran.stdout.find("mv -n ").expect("the command")..];
    let back = Command::new("sh")
        .arg("-c")
        .arg(command.trim_end())
        .output()
        .expect("sh runs");
    assert!(back.status.success(), "{back:?}");
    assert_old_in(&dir);
    assert_eq!(
        files::read_bytes(dir.join("held/abc.held")).unwrap(),
        b"a held fact"
    );
    assert!(marker_visible(&env, &dir));
    assert_eq!(judged(&env), "previous 7");
    assert_eq!(
        tree(&dir.join(ASIDE)),
        Vec::<String>::new(),
        "nothing left in it"
    );
}

/// A store this build opens is not moved: nothing is said and nothing changes.
#[test]
fn test_a_current_store_is_left_and_nothing_is_said() {
    let env = Env::new();
    let dir = data(&env);
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), CURRENT);
    files::mkdirs(dir.join("held"));
    files::put(dir.join("held/abc.held"), b"a held fact");
    let before = tree(&dir);
    let ran = step(&env);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("", ""));
    assert_eq!(tree(&dir), before);
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), CURRENT);
}

/// With no store there is nothing to move: nothing is said and nothing is made.
#[test]
fn test_no_store_moves_nothing_and_makes_nothing() {
    let env = Env::new();
    let ran = step(&env);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("", ""));
    assert!(!files::exists(data(&env)));
    let dir = data(&env);
    files::mkdirs(&dir);
    files::mkdirs(dir.join("held"));
    let ran = step(&env);
    assert_eq!((ran.code, ran.stdout.as_str()), (0, ""));
    assert!(files::exists(dir.join("held")), "holds with no store stay");
}

/// Twice in a row: the second run finds no store and does nothing.
#[test]
fn test_running_it_twice_does_nothing_the_second_time() {
    let env = Env::new();
    let dir = planted_old(&env);
    assert_eq!(step(&env).code, 0);
    let after_first = tree(&dir);
    let again = step(&env);
    assert_eq!(again.code, 0, "{}", again.said());
    assert_eq!((again.stdout.as_str(), again.stderr.as_str()), ("", ""));
    assert_eq!(tree(&dir), after_first);
}

/// A name already taken is never written over: the move goes to the next free name, and what
/// was in the taken one is untouched.
#[test]
fn test_a_taken_name_gets_another_and_is_left_as_it_was() {
    let env = Env::new();
    let dir = planted_old(&env);
    files::mkdirs(dir.join(ASIDE));
    files::put(dir.join(ASIDE).join("ctxloom.db"), b"an earlier one");
    let ran = step(&env);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert!(ran.stdout.contains(&format!("{ASIDE}-2")), "{}", ran.stdout);
    assert_eq!(
        files::read_bytes(dir.join(ASIDE).join("ctxloom.db")).unwrap(),
        b"an earlier one"
    );
    assert_old_in(&dir.join(format!("{ASIDE}-2")));
}

/// A daemon that still holds its lock stops the install, and the old store is as it was.
#[test]
fn test_a_daemon_that_holds_its_lock_stops_the_move() {
    let env = Env::new();
    let dir = planted_old(&env);
    files::mkdirs(dir.join("daemon"));
    let lock = dir.join("daemon/daemon.lock");
    let mut holder = Command::new(crate::tests::binary())
        .args(["test", "hold-lock"])
        .arg(&lock)
        .env_clear()
        .env("HOME", env.home())
        .env("TMPDIR", crate::tests::temp_root())
        .env(crate::tests::LIFELINE, crate::tests::lifeline())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the holder starts");
    let deadline = Instant::now() + Duration::from_secs(10);
    while file_lock::lock_within(&*files::fs(), &lock, Duration::ZERO).is_ok() {
        assert!(Instant::now() < deadline, "the holder never took the lock");
        std::thread::sleep(Duration::from_millis(20));
    }
    let before = tree(&dir);
    let ran = step(&env);
    let _ = holder.kill();
    let _ = holder.wait();
    assert_eq!(ran.code, 1, "{}", ran.said());
    assert!(ran.stderr.contains("FAIL install"), "{}", ran.stderr);
    assert!(ran.stderr.contains("daemon.lock"), "{}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert_old_in(&dir);
    assert_eq!(tree(&dir), before);
}

/// A process with the store open stops the install: the old store is as it was.
#[test]
fn test_a_process_with_the_store_open_stops_the_move() {
    let env = Env::new();
    let dir = planted_old(&env);
    let open = files::open_read(dir.join("ctxloom.db")).expect("the store opens");
    let mut holder = Command::new("sleep")
        .arg("60")
        .stdin(Stdio::from(open))
        .spawn()
        .expect("sleep starts");
    let before = tree(&dir);
    let ran = step(&env);
    let _ = holder.kill();
    let _ = holder.wait();
    assert_eq!(ran.code, 1, "{}", ran.said());
    assert!(ran.stderr.contains("FAIL install"), "{}", ran.stderr);
    assert!(
        ran.stderr.contains(&format!("pid {}", holder.id())),
        "it names the process: {}",
        ran.stderr
    );
    assert_old_in(&dir);
    assert_eq!(tree(&dir), before);
}

/// Whether this process may ignore directory permissions (root does).
fn ignores_permissions() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
        .unwrap_or(true)
}

/// A rename that fails partway (the holds directory cannot be moved: a directory moved to another
/// parent needs write permission on itself): what had moved is renamed back, no directory is left,
/// the install stops and the old store is as it was, judged previous again.
#[test]
fn test_a_rename_that_fails_partway_puts_back_what_moved() {
    if ignores_permissions() {
        eprintln!(
            "SKIP: a process that ignores directory permissions cannot be made to fail a rename"
        );
        return;
    }
    let env = Env::new();
    let dir = planted_old(&env);
    let held = dir.join("held");
    let mode = |bits: u32| files::set_mode(&held, bits);
    mode(0o555);
    let before = tree(&dir);
    let ran = step(&env);
    mode(0o755);
    assert_eq!(ran.code, 1, "{}", ran.said());
    assert!(ran.stderr.contains("FAIL install"), "{}", ran.stderr);
    assert!(ran.stderr.contains("put back"), "{}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert_old_in(&dir);
    assert_eq!(tree(&dir), before, "no directory is left behind");
    assert_eq!(judged(&env), "previous 7");
    assert_stays(&dir);
}

/// A rename across filesystems (the holds directory is its own mount, which a rename cannot move)
/// fails the same way, inside a private mount namespace.
#[test]
fn test_a_holds_directory_on_another_filesystem_stops_the_move() {
    let env = Env::new();
    let dir = planted_old(&env);
    let held = dir.join("held");
    let probe = Command::new("unshare").args(["-rm", "true"]).output();
    if !probe.is_ok_and(|out| out.status.success()) {
        eprintln!("SKIP: no private mount namespace here, so no second filesystem");
        return;
    }
    let before = tree(&dir);
    let ran = {
        let mut command = Command::new("unshare");
        command
            .args([
                "-rm",
                "sh",
                "-c",
                "mount -t tmpfs t \"$1\" && shift && exec \"$@\"",
            ])
            .arg("sh")
            .arg(&held)
            .arg(script())
            .args(["--stamp", STAMP])
            .arg(crate::tests::binary())
            .arg(&dir)
            .env_clear()
            .env("HOME", env.home())
            .env("TMPDIR", crate::tests::temp_root())
            .env(crate::tests::LIFELINE, crate::tests::lifeline())
            .current_dir(env.home());
        if let Some(path) = crate::tests::host_var("PATH") {
            command.env("PATH", path);
        }
        Ran::of(command.output().expect("unshare runs"))
    };
    assert_eq!(ran.code, 1, "{}", ran.said());
    assert!(ran.stderr.contains("FAIL install"), "{}", ran.stderr);
    assert_old_in(&dir);
    assert_eq!(tree(&dir), before);
}

/// A file the build cannot judge as a store stops the install and is left where it is.
#[test]
fn test_a_file_that_cannot_be_judged_stops_the_move() {
    let env = Env::new();
    let dir = data(&env);
    files::mkdirs(&dir);
    files::put(
        dir.join("ctxloom.db"),
        b"this is not a database at all, but it is longer than a header would be.....",
    );
    let ran = step(&env);
    assert_eq!(ran.code, 1, "{}", ran.said());
    assert!(ran.stderr.contains("FAIL install"), "{}", ran.stderr);
    assert!(
        files::exists(dir.join("ctxloom.db")),
        "the file is where it was"
    );
    assert!(!files::exists(dir.join(ASIDE)));
}

/// A call that is not `[--stamp S] BINARY HOME` is refused.
#[test]
fn test_a_malformed_call_is_refused() {
    let ran = Command::new(script())
        .arg("only-one")
        .env_clear()
        .env("PATH", crate::tests::host_var("PATH").unwrap_or_default())
        .output()
        .expect("the step runs");
    assert_eq!(ran.status.code(), Some(2));
}
