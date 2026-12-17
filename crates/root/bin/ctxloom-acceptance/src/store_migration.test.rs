//! A store written by the previous generation (angzarr's migrations 1 to 7, frozen as
//! `fixtures/store/ctxloom-migration-7.db`) cannot be opened by this build: its first use is
//! refused, naming the previous build, and the store is left as it was.

use std::path::PathBuf;

use super::Env;
use crate::tests::files;

const STORE: &[u8] = include_bytes!("../fixtures/store/ctxloom-migration-7.db");

/// `.ctxloom` of `home`, holding the frozen store as `ctxloom.db`.
fn planted(env: &Env) -> PathBuf {
    let dir = env.home().join(".ctxloom");
    files::mkdirs(&dir);
    files::put(dir.join("ctxloom.db"), STORE);
    dir
}

/// An old store is refused at its first use, with the code that names the previous generation, and
/// the store is the bytes it was, with nothing made beside it and nothing backed up.
#[test]
fn test_an_old_store_is_refused_at_its_first_use_and_left_byte_identical() {
    let env = Env::new();
    let dir = planted(&env);
    let before = files::children(&dir);
    let ran = env.run(&["test", "record", "--format", "json"]);
    assert_ne!(ran.code, 0, "{}", ran.said());
    assert!(
        ran.said()
            .contains("ctxloom-store-sqlite-previous-generation"),
        "{}",
        ran.said()
    );
    assert_eq!(files::read_bytes(dir.join("ctxloom.db")).unwrap(), STORE);
    assert_eq!(files::children(&dir), before, "nothing is made");
}
