//! The bindings table: which hint is the screen's own and which is general,
//! and how the rows wrap so that no hint is hidden.

use super::{bar_rows, general_rows, scope_rows, Scope, BINDINGS};

const WIDE: usize = 200;
const SCOPES: [Scope; 4] = [Scope::Table, Scope::Asks, Scope::Log, Scope::Details];

fn joined(rows: &[String]) -> String {
    rows.join("\n")
}

/// The general hint row is one line naming tab and quit, the keys that work on every pane.
#[test]
fn test_the_general_row_names_tab_and_quit() {
    let rows = general_rows(WIDE);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].contains("tab next pane"), "{rows:?}");
    assert!(rows[0].contains("q quit"), "{rows:?}");
}

/// A pane's own hint rows never repeat the general tab and quit hints, which are drawn once on their own row.
#[test]
fn test_each_scopes_rows_hold_its_own_hints_and_not_the_general_ones() {
    for scope in SCOPES {
        let rows = joined(&scope_rows(scope, true, WIDE));
        assert!(!rows.trim().is_empty(), "{scope:?} has a row");
        assert!(!rows.contains("q quit"), "{scope:?}: {rows:?}");
        assert!(!rows.contains("tab next pane"), "{scope:?}: {rows:?}");
    }
    assert!(!joined(&general_rows(WIDE)).contains("filter"));
    assert!(!joined(&general_rows(WIDE)).contains("pgup"));
}

/// Each pane shows only its own keys, so the table's filter hint is not on the log and the log's paging hint is not on the table.
#[test]
fn test_a_scopes_hints_are_not_another_scopes() {
    let table = joined(&scope_rows(Scope::Table, true, WIDE));
    let log = joined(&scope_rows(Scope::Log, true, WIDE));
    assert!(table.contains("f filter") && !log.contains("f filter"));
    assert!(log.contains("pgup/pgdn page") && !table.contains("pgup"));
    assert!(joined(&scope_rows(Scope::Details, true, WIDE)).contains("esc back to log"));
    assert!(joined(&scope_rows(Scope::Asks, true, WIDE)).contains("up/down ask"));
}

/// A hint row wider than the terminal wraps between hints onto more rows, so no hint is cut off or hidden.
#[test]
fn test_a_row_that_does_not_fit_wraps_onto_more_rows_and_loses_no_hint() {
    let whole = scope_rows(Scope::Table, true, WIDE);
    assert_eq!(whole.len(), 1, "{whole:?}");
    let narrow = scope_rows(Scope::Table, true, 40);
    assert!(narrow.len() > 1, "{narrow:?}");
    for row in &narrow {
        assert!(row.chars().count() <= 40, "{row:?}");
        assert!(row.starts_with(' ') && !row.trim().is_empty(), "{row:?}");
    }
    assert_eq!(
        narrow
            .iter()
            .map(|r| r.trim())
            .collect::<Vec<_>>()
            .join("  "),
        whole[0].trim(),
        "the same hints in the same order, cut only between hints"
    );
    assert!(!joined(&narrow).contains('\u{2026}'));
}

/// The bar draws the pane's own rows first and the general row last.
#[test]
fn test_the_general_rows_come_last_in_the_bar() {
    let bar = bar_rows(Scope::Table, true, 40);
    let own = scope_rows(Scope::Table, true, 40);
    assert_eq!(bar.len(), own.len() + 1);
    assert_eq!(&bar[..own.len()], &own[..]);
    assert!(bar.last().unwrap().contains("q quit"), "{bar:?}");
}

/// At 80 columns every hint of every pane, with or without asks waiting, is still in the bar.
#[test]
fn test_at_80_columns_every_hint_of_every_scope_is_in_the_bar() {
    for scope in SCOPES {
        for asks in [false, true] {
            let bar = bar_rows(scope, asks, 80);
            for row in &bar {
                assert!(row.chars().count() <= 80, "{row:?}");
            }
            let text = joined(&bar);
            for binding in BINDINGS.iter().filter(|b| {
                (b.scope == scope || b.scope == Scope::General) && (asks || !b.needs_ask)
            }) {
                assert!(
                    text.contains(binding.hint),
                    "{scope:?}: {:?} in {bar:?}",
                    binding.hint
                );
            }
        }
    }
}

/// A binding with no keys would show a hint for a key that does nothing, so each names at least one.
#[test]
fn test_every_binding_names_at_least_one_key() {
    for binding in BINDINGS {
        assert!(!binding.keys.is_empty(), "{}", binding.hint);
    }
}

/// The answer hint appears only while an ask waits, since the digit keys do nothing otherwise.
#[test]
fn test_the_answer_hint_is_in_a_row_only_while_asks_wait() {
    assert!(joined(&scope_rows(Scope::Table, true, WIDE)).contains("1-9 answer"));
    assert!(!joined(&scope_rows(Scope::Table, false, WIDE)).contains("answer"));
}

/// The table names its two title keys by what they do: `t` sets a title by hand and `g` has one generated.
#[test]
fn test_the_two_title_hints_say_what_each_does() {
    let rows = joined(&scope_rows(Scope::Table, false, WIDE));
    assert!(rows.contains("t set title"), "{rows:?}");
    assert!(rows.contains("g auto-title"), "{rows:?}");
    assert!(!rows.contains("retitle"), "{rows:?}");
}
