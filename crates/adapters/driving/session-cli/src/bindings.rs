//! The keys the screen answers to, said once: each binding is the screen's
//! own (a scope) or general, and the two bottom rows are read from this
//! table, so the hints cannot name a key the screen does not take. The key
//! handling is [`Screen::key`](crate::screen::Screen::key); the table's
//! `keys` are pressed against it in the screen's tests.

use crate::screen::{Frame, Key};

/// Where a binding applies: one screen of the display, or everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere; the lower bar row.
    General,
    /// The session table has the focus.
    Table,
    /// The waiting asks have the focus.
    Asks,
    /// The log has the focus.
    Log,
    /// The details of the selected session are open.
    Details,
}

/// One key hint and the keys it names.
pub struct Binding {
    pub scope: Scope,
    /// The hint, as the bar says it.
    pub hint: &'static str,
    /// Whether the hint is said only while the selected session has an ask
    /// waiting.
    pub needs_ask: bool,
    /// Keys that do what the hint says; the screen's tests press them, so a
    /// hint for a key the screen ignores fails there. Test builds only: the
    /// bar says the hint and never reads the keys.
    #[cfg(test)]
    pub keys: &'static [Key],
}

const fn bind(scope: Scope, hint: &'static str, _keys: &'static [Key]) -> Binding {
    Binding {
        scope,
        hint,
        needs_ask: false,
        #[cfg(test)]
        keys: _keys,
    }
}

const fn needing_ask(binding: Binding) -> Binding {
    Binding {
        needs_ask: true,
        ..binding
    }
}

/// Every hint, most useful first: a row that does not fit loses its tail.
pub const BINDINGS: &[Binding] = &[
    needing_ask(bind(Scope::Table, "1-9 answer", &[Key::Digit(1)])),
    bind(
        Scope::Table,
        "enter/d details",
        &[Key::Enter, Key::Char('d')],
    ),
    bind(Scope::Table, "m message", &[Key::Char('m')]),
    bind(Scope::Table, "t set title", &[Key::Char('t')]),
    bind(Scope::Table, "g regenerate title", &[Key::Char('g')]),
    bind(Scope::Table, "c close", &[Key::Char('c')]),
    bind(Scope::Table, "x stop", &[Key::Char('x')]),
    bind(Scope::Table, "f filter", &[Key::Char('f')]),
    bind(Scope::Table, "s sort", &[Key::Char('s')]),
    bind(Scope::Table, "r reverse", &[Key::Char('r')]),
    bind(Scope::Table, "e ended", &[Key::Char('e')]),
    bind(Scope::Table, "up/down select", &[Key::Down, Key::Up]),
    bind(Scope::Asks, "up/down ask", &[Key::Down, Key::Up]),
    bind(Scope::Asks, "1-9 answer", &[Key::Digit(1)]),
    bind(Scope::Log, "pgup/pgdn page", &[Key::PageUp, Key::PageDown]),
    bind(Scope::Log, "home oldest", &[Key::Home]),
    bind(Scope::Log, "end newest", &[Key::End]),
    bind(Scope::Log, "wheel scroll", &[Key::WheelUp, Key::WheelDown]),
    bind(Scope::Details, "esc back to log", &[Key::Esc]),
    bind(Scope::Details, "up/down select", &[Key::Down, Key::Up]),
    bind(Scope::General, "tab next pane", &[Key::Tab]),
    bind(Scope::General, "q quit", &[Key::Char('q')]),
];

/// The scope `frame` is showing.
pub fn scope_of(frame: &Frame) -> Scope {
    match (frame.details_open, frame.asks_focused, frame.log_focused) {
        (true, ..) => Scope::Details,
        (_, _, true) => Scope::Log,
        (_, true, _) => Scope::Asks,
        _ => Scope::Table,
    }
}

/// The hints of `scope` as one row of at most `width` columns: a leading
/// space, the hints two spaces apart, and where they do not all fit, an
/// ellipsis after the last whole hint that does.
fn row_of(scope: Scope, asks: bool, width: usize) -> String {
    let hints: Vec<&str> = BINDINGS
        .iter()
        .filter(|b| b.scope == scope && (asks || !b.needs_ask))
        .map(|b| b.hint)
        .collect();
    let whole = format!(" {}", hints.join("  "));
    if whole.chars().count() <= width {
        return whole;
    }
    let mut row = String::new();
    for hint in hints {
        let next = format!("{row} {hint}");
        // The ellipsis must still fit after it, two columns for " \u{2026}".
        if next.chars().count() + 2 > width {
            break;
        }
        row = format!("{next} ");
    }
    format!(
        "{}\u{2026}",
        if row.is_empty() { " " } else { row.as_str() }
    )
}

/// The screen's own row for `scope`, cut to `width`; `asks` is whether an
/// ask waits.
pub fn scope_row(scope: Scope, asks: bool, width: usize) -> String {
    row_of(scope, asks, width)
}

/// The general row, cut to `width`.
pub fn general_row(width: usize) -> String {
    row_of(Scope::General, true, width)
}

#[cfg(test)]
#[path = "bindings.test.rs"]
mod tests;
