use super::HeldLock;

/// A held session lock names its file, and its Debug shows that path and
/// nothing of the guard.
#[test]
fn a_held_lock_names_its_path_and_renders_it() {
    let held = HeldLock::new("/p/.ctxloom/sessions/s/session.lock".to_string(), ());
    assert_eq!(held.path(), "/p/.ctxloom/sessions/s/session.lock");
    assert_eq!(
        format!("{held:?}"),
        r#"HeldLock { path: "/p/.ctxloom/sessions/s/session.lock" }"#
    );
}
