//! Ids and the store, through the binary's test-only commands: minted
//! session ids are drawn at random, a run id is fixed by its session and
//! incarnation, and `Stores::open` opens the one store,
//! `~/.ctxloom/ctxloom.db`, under a temp home, never the real one (T14, D26).
//! The ids' shapes are `ctxloom-compose`'s unit tests (`session_name`,
//! `run_id`).

use std::collections::BTreeSet;

use super::{run, Env};
use crate::tests::files;

const SESSION: &str = "0197a5c0-1b6e-7a41-8c3d-5e2f4a9b7d10";
const OTHER_SESSION: &str = "0197a5c0-1b6e-7a41-8c3d-5e2f4a9b7d11";

fn minted_session() -> String {
    let ran = run(&["test", "session-id"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stderr, "");
    ran.stdout.trim_end().to_string()
}

/// The binary's minted session ids differ from draw to draw, so two sessions do not share a name.
#[test]
fn test_session_ids_are_drawn_at_random() {
    let drawn: BTreeSet<String> = (0..8).map(|_| minted_session()).collect();
    assert!(drawn.len() > 1, "{drawn:?}");
}

fn run_id(session: &str, incarnation: &str) -> String {
    let ran = run(&["test", "run-id", session, incarnation]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stderr, "");
    ran.stdout.trim_end().to_string()
}

/// The binary's run id is fixed by its session and incarnation: the same pair gives the same id, another incarnation or session another.
#[test]
fn test_a_run_id_is_a_function_of_its_session_and_incarnation() {
    let first = run_id(SESSION, "1");
    assert_eq!(run_id(SESSION, "1"), first, "the same inputs, the same id");
    assert_ne!(run_id(SESSION, "2"), first, "another incarnation");
    assert_ne!(run_id(OTHER_SESSION, "1"), first, "another session");
}

/// The one store opens as a SQLite file at `~/.ctxloom/ctxloom.db` under the home, and no project gets a store, or taskloom's store, of its own.
#[test]
fn test_the_one_store_opens_under_the_home_s_app_directory() {
    let env = Env::new();
    let project = format!("s0-store-{}", std::process::id());
    let ran = env.run(&["test", "open-store", &project]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let db = env.home().join(".ctxloom/ctxloom.db");
    assert_eq!(
        std::path::Path::new(ran.stdout.trim_end()),
        db,
        "it says where: {}",
        ran.said()
    );
    let bytes = files::read_bytes(&db).unwrap_or_else(|e| panic!("{}: {e}", db.display()));
    assert!(bytes.starts_with(b"SQLite format 3\0"), "a SQLite database");
    let beside = env.home().join(".ctxloom/projects").join(&project);
    assert!(
        !files::exists(beside.join("state.db")),
        "taskloom's store is not ctxloom's (D26)"
    );
    assert!(
        !files::exists(beside.join("ctxloom.db")),
        "no project has a store of its own (T14)"
    );
}

/// A test's store is made under its temporary home, and nothing is made under the real one.
#[test]
fn test_the_store_never_opens_under_the_real_home() {
    let project = format!("s0-real-home-{}", std::process::id());
    let env = Env::new();
    let ran = env.run(&["test", "open-store", &project]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert!(
        files::exists(env.home().join(".ctxloom/ctxloom.db")),
        "made under the temp home"
    );
    if let Some(real) = crate::tests::host_var("HOME") {
        let there = std::path::Path::new(&real)
            .join(".ctxloom/projects")
            .join(&project);
        assert!(!files::exists(&there), "{} was made", there.display());
    }
}
