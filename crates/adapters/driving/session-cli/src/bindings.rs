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
    bind(Scope::Table, "enter details", &[Key::Enter, Key::Char('d')]),
    bind(Scope::Table, "m msg", &[Key::Char('m')]),
    bind(Scope::Table, "t set title", &[Key::Char('t')]),
    bind(Scope::Table, "g auto-title", &[Key::Char('g')]),
    bind(Scope::Table, "c close", &[Key::Char('c')]),
    bind(Scope::Table, "x stop", &[Key::Char('x')]),
    bind(Scope::Table, "f filter", &[Key::Char('f')]),
    bind(Scope::Table, "s sort", &[Key::Char('s')]),
    bind(Scope::Table, "r reverse", &[Key::Char('r')]),
    bind(Scope::Table, "e ended", &[Key::Char('e')]),
    bind(Scope::Asks, "up/down ask", &[Key::Down, Key::Up]),
    bind(Scope::Asks, "1-9 answer", &[Key::Digit(1)]),
    bind(Scope::Log, "pgup/pgdn page", &[Key::PageUp, Key::PageDown]),
    bind(Scope::Log, "home oldest", &[Key::Home]),
    bind(Scope::Log, "end newest", &[Key::End]),
    bind(Scope::Log, "wheel scroll", &[Key::WheelUp, Key::WheelDown]),
    bind(Scope::Details, "esc back to log", &[Key::Esc]),
    bind(Scope::Details, "a agent desc", &[Key::Char('a')]),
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

/// The hints of `scope` laid out in rows of at most `width` columns: each
/// row a leading space and its hints two spaces apart, a hint never split,
/// the next one starting a new row where it does not fit. None is dropped.
fn rows_of(scope: Scope, asks: bool, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for binding in BINDINGS
        .iter()
        .filter(|b| b.scope == scope && (asks || !b.needs_ask))
    {
        match rows.last_mut() {
            Some(row) if row.chars().count() + 2 + binding.hint.chars().count() <= width => {
                row.push_str("  ");
                row.push_str(binding.hint);
            }
            _ => rows.push(format!(" {}", binding.hint)),
        }
    }
    rows
}

/// The screen's own rows for `scope`; `asks` is whether an ask waits.
pub fn scope_rows(scope: Scope, asks: bool, width: usize) -> Vec<String> {
    rows_of(scope, asks, width)
}

/// The general rows.
pub fn general_rows(width: usize) -> Vec<String> {
    rows_of(Scope::General, true, width)
}

/// The whole bar: the screen's own rows, then the general ones, last.
pub fn bar_rows(scope: Scope, asks: bool, width: usize) -> Vec<String> {
    let mut rows = scope_rows(scope, asks, width);
    rows.extend(general_rows(width));
    rows
}

#[cfg(test)]
#[path = "bindings.test.rs"]
mod tests;
