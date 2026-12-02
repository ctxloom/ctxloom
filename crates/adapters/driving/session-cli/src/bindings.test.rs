//! The bindings table: which hint is the screen's own and which is general.

use super::{general_row, scope_row, Scope, BINDINGS};

const WIDE: usize = 200;

#[test]
fn test_the_general_row_names_tab_and_quit() {
    let row = general_row(WIDE);
    assert!(row.contains("tab next pane"), "{row:?}");
    assert!(row.contains("q quit"), "{row:?}");
}

#[test]
fn test_each_scopes_row_holds_its_own_hints_and_not_the_general_ones() {
    for scope in [Scope::Table, Scope::Asks, Scope::Log, Scope::Details] {
        let row = scope_row(scope, true, WIDE);
        assert!(!row.trim().is_empty(), "{scope:?} has a row");
        assert!(!row.contains("q quit"), "{scope:?}: {row:?}");
        assert!(!row.contains("tab next pane"), "{scope:?}: {row:?}");
    }
    assert!(!general_row(WIDE).contains("filter"));
    assert!(!general_row(WIDE).contains("pgup"));
}

#[test]
fn test_a_scopes_hints_are_not_another_scopes() {
    assert!(scope_row(Scope::Table, true, WIDE).contains("f filter"));
    assert!(!scope_row(Scope::Log, true, WIDE).contains("f filter"));
    assert!(scope_row(Scope::Log, true, WIDE).contains("pgup/pgdn page"));
    assert!(!scope_row(Scope::Table, true, WIDE).contains("pgup"));
    assert!(scope_row(Scope::Details, true, WIDE).contains("esc back to log"));
    assert!(scope_row(Scope::Asks, true, WIDE).contains("up/down ask"));
}

#[test]
fn test_a_row_that_does_not_fit_ends_after_its_last_whole_hint_with_an_ellipsis() {
    let full = scope_row(Scope::Table, true, WIDE);
    let cut = scope_row(Scope::Table, true, 40);
    assert!(cut.chars().count() <= 40, "{cut:?}");
    assert!(cut.ends_with('\u{2026}'), "{cut:?}");
    let kept = cut.trim_end_matches('\u{2026}').trim_end();
    assert!(full.starts_with(kept), "{cut:?} is a prefix of {full:?}");
    let next = full[kept.len()..].trim_start();
    assert!(
        BINDINGS.iter().any(|b| next.starts_with(b.hint)),
        "cut at a hint boundary: {kept:?} | {next:?}"
    );
}

#[test]
fn test_a_row_that_fits_has_no_ellipsis() {
    assert!(!scope_row(Scope::Log, true, WIDE).contains('\u{2026}'));
    assert!(!general_row(WIDE).contains('\u{2026}'));
}

#[test]
fn test_every_binding_names_at_least_one_key() {
    for binding in BINDINGS {
        assert!(!binding.keys.is_empty(), "{}", binding.hint);
    }
}

#[test]
fn test_the_answer_hint_is_in_a_row_only_while_asks_wait() {
    assert!(scope_row(Scope::Table, true, WIDE).contains("1-9 answer"));
    assert!(!scope_row(Scope::Table, false, WIDE).contains("answer"));
}

#[test]
fn test_the_two_title_hints_say_what_each_does() {
    let row = scope_row(Scope::Table, false, WIDE);
    assert!(row.contains("t set title"), "{row:?}");
    assert!(row.contains("g regenerate title"), "{row:?}");
    assert!(!row.contains("retitle"), "{row:?}");
}
