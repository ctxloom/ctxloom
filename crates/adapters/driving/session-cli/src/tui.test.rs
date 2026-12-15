//! What the terminal's painting and keys come to, on ratatui's test
//! backend: no terminal is taken.

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

use super::{colour_wanted, columns_of, input_of, named, paint, utf8_wanted, wrap, Look};
use crate::bindings::{bar_rows, scope_of};
use crate::screen::{Frame, Key, Mark, Tone};

fn look(colour: bool) -> Look {
    Look {
        colour,
        utf8: true,
        ahead: 0,
    }
}

fn frame() -> Frame {
    Frame {
        header: "ctxloom deck  scope: this project  filter: none  sort: tree".to_string(),
        status: vec![],
        columns: "NAME STATE".to_string(),
        rows: vec!["amber live".to_string(), "brisk live".to_string()],
        selected: Some(1),
        asks_title: "--- asks of brisk".to_string(),
        asks: vec![],
        log_title: "--- log of brisk".to_string(),
        log: (0..30).map(|n| format!("  entry {n}")).collect(),
        alerts: vec![],
        bell: false,
        ..Frame::default()
    }
}

fn painted(width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
    terminal
        .draw(|screen| paint(screen, &frame(), &look(true)))
        .expect("it paints");
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// The table is drawn above the asks pane and the asks pane above the log, and the selected row carries the `>` mark.
#[test]
fn the_table_is_above_the_pane_and_the_selected_row_is_marked() {
    let asked = Frame {
        asks: vec!["> ask-a Bash".to_string()],
        ask_marks: vec![vec![]],
        asks_waiting: true,
        asks_banner: None,
        ..frame()
    };
    let lines = painted_rows(&asked, 80);
    let at = |needle: &str| lines.iter().position(|l| l.contains(needle));
    assert!(at("NAME STATE") < at("asks of brisk"), "{lines:#?}");
    assert!(at("asks of brisk") < at("log of brisk"), "{lines:#?}");
    assert!(
        lines.iter().any(|l| l.starts_with("> brisk live")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("  amber live")),
        "{lines:#?}"
    );
}

/// A log pane too short for its entries shows the newest, not the oldest.
#[test]
fn a_pane_too_short_for_the_log_shows_its_newest_lines() {
    let lines = painted(80, 14);
    assert!(lines.iter().any(|l| l.contains("entry 29")), "{lines:#?}");
    assert!(!lines.iter().any(|l| l.contains("entry 0 ")), "{lines:#?}");
}

/// Terminal keys map to the screen's keys, with Ctrl-C meaning quit and unknown keys mapping to none.
#[test]
fn terminal_keys_are_the_screens() {
    let none = KeyModifiers::NONE;
    assert_eq!(named(KeyCode::Down, none), Some(Key::Down));
    assert_eq!(named(KeyCode::Char('2'), none), Some(Key::Digit(2)));
    assert_eq!(named(KeyCode::Char('q'), none), Some(Key::Char('q')));
    assert_eq!(
        named(KeyCode::Char('c'), KeyModifiers::CONTROL),
        Some(Key::Char('q'))
    );
    assert_eq!(named(KeyCode::F(5), none), None);
}

/// A row with an ask waiting is painted red and bold and other rows are not.
#[test]
fn test_a_row_with_an_ask_waiting_is_painted_red_and_bold_and_the_others_are_not() {
    let buffer = painted_buffer(true);
    let (amber, brisk) = (row_of(&buffer, "amber live"), row_of(&buffer, "brisk live"));
    assert_eq!(buffer[(4, amber)].fg, Color::Red);
    assert!(buffer[(4, amber)].modifier.contains(Modifier::BOLD));
    assert_ne!(buffer[(4, brisk)].fg, Color::Red);
}

fn painted_buffer(colour: bool) -> ratatui::buffer::Buffer {
    let mut alerted = frame();
    alerted.alerts = vec![0];
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).expect("a test terminal");
    terminal
        .draw(|screen| paint(screen, &alerted, &look(colour)))
        .expect("it paints");
    terminal.backend().buffer().clone()
}

fn row_of(buffer: &ratatui::buffer::Buffer, text: &str) -> u16 {
    (0..20)
        .find(|&y| {
            (0..80)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .contains(text)
        })
        .unwrap_or_else(|| panic!("no row {text}"))
}

/// With colour off, nothing is painted in a colour, and a row with an ask waiting still stands out by being bold.
#[test]
fn test_without_colour_nothing_is_painted_in_a_colour_and_the_row_still_stands_out() {
    let buffer = painted_buffer(false);
    let amber = row_of(&buffer, "amber live");
    for y in 0..20 {
        for x in 0..80 {
            assert_eq!(buffer[(x, y)].fg, Color::Reset, "colour at {x},{y}");
        }
    }
    assert!(buffer[(4, amber)].modifier.contains(Modifier::BOLD));
}

fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_string())
    }
}

/// Colour is wanted on a terminal whose `TERM` supports it.
#[test]
fn test_colour_is_wanted_on_a_terminal_that_has_it() {
    assert!(colour_wanted(env(&[("TERM", "xterm-256color")])));
}

/// A non-empty `NO_COLOR` turns colour off, whatever the terminal.
#[test]
fn test_no_colour_when_no_color_is_set_to_anything_non_empty() {
    assert!(!colour_wanted(env(&[("TERM", "xterm"), ("NO_COLOR", "1")])));
}

/// An empty `NO_COLOR` does not turn colour off.
#[test]
fn test_an_empty_no_color_does_not_turn_colour_off() {
    assert!(colour_wanted(env(&[("TERM", "xterm"), ("NO_COLOR", "")])));
}

/// A dumb terminal, or no `TERM` at all, gets no colour.
#[test]
fn test_no_colour_on_a_dumb_terminal_or_with_no_term() {
    assert!(!colour_wanted(env(&[("TERM", "dumb")])));
    assert!(!colour_wanted(env(&[])));
}

/// A UTF-8 locale is recognised in `LC_ALL`, `LC_CTYPE` or `LANG`, whatever its case or spelling.
#[test]
fn test_a_utf8_locale_is_found_by_lc_all_then_lc_ctype_then_lang() {
    assert!(utf8_wanted(env(&[("LANG", "en_US.UTF-8")])));
    assert!(utf8_wanted(env(&[("LC_CTYPE", "C.utf8")])));
    assert!(utf8_wanted(env(&[("LC_ALL", "de_DE.Utf-8")])));
}

/// The first locale variable that is set and non-empty decides, so a non-UTF-8 `LC_ALL` beats a UTF-8 `LANG`.
#[test]
fn test_the_first_locale_variable_set_decides() {
    assert!(!utf8_wanted(env(&[
        ("LC_ALL", "C"),
        ("LANG", "en_US.UTF-8")
    ])));
    assert!(utf8_wanted(env(&[("LC_ALL", ""), ("LANG", "en_US.UTF-8")])));
    assert!(!utf8_wanted(env(&[
        ("LC_CTYPE", "POSIX"),
        ("LANG", "en_US.UTF-8")
    ])));
}

/// No locale, or a non-UTF-8 one, is not UTF-8.
#[test]
fn test_no_locale_or_a_non_utf8_one_is_not_utf8() {
    assert!(!utf8_wanted(env(&[])));
    assert!(!utf8_wanted(env(&[("LANG", "en_US.ISO-8859-1")])));
}

/// Colour and UTF-8 are judged from the environment independently of each other, and the default look has neither.
#[test]
fn test_the_look_is_each_part_judged_alone() {
    let look = Look::of(env(&[
        ("TERM", "xterm"),
        ("NO_COLOR", "1"),
        ("LANG", "C.UTF-8"),
    ]));
    assert_eq!(
        look,
        Look {
            colour: false,
            utf8: true,
            ahead: 0
        }
    );
    assert_eq!(
        Look::default(),
        Look {
            colour: false,
            utf8: false,
            ahead: 0
        }
    );
}

// The display paints the tones the frame carries, in colour only where
// colour is wanted.

fn toned() -> Frame {
    let mark = |at, len, tone| Mark { at, len, tone };
    Frame {
        status: vec!["answer? [y/N]".to_string()],
        status_marks: vec![vec![mark(0, 13, Tone::Strong)]],
        columns: "NAME STATE".to_string(),
        rows: vec![
            "amber live 3m".to_string(),
            "brisk ended 2h".to_string(),
            "cobalt ! ASK 9s".to_string(),
        ],
        row_marks: vec![
            vec![mark(6, 4, Tone::Live), mark(11, 2, Tone::Quiet)],
            vec![mark(6, 5, Tone::Ended), mark(12, 2, Tone::Quiet)],
            vec![mark(7, 5, Tone::Ask), mark(13, 2, Tone::Quiet)],
        ],
        selected: None,
        asks: vec![
            "> ask-a Bash rm".to_string(),
            "    1 allow-once".to_string(),
            "  ask-b answered deny".to_string(),
        ],
        ask_marks: vec![
            vec![mark(0, 1, Tone::Cursor)],
            vec![mark(4, 1, Tone::Cursor)],
            vec![mark(0, 22, Tone::Quiet)],
        ],
        log: vec![
            "  01:01:01 user: hi".to_string(),
            "  01:01:02 tool Bash: make".to_string(),
            "  01:01:03 tool Bash: make (exit 2)".to_string(),
            "  01:01:04 started".to_string(),
            "  01:01:05 assistant: ok".to_string(),
        ],
        log_marks: vec![
            vec![mark(2, 8, Tone::Quiet), mark(11, 8, Tone::User)],
            vec![mark(2, 8, Tone::Quiet), mark(11, 14, Tone::Tool)],
            vec![mark(2, 8, Tone::Quiet), mark(11, 22, Tone::Fault)],
            vec![mark(2, 8, Tone::Quiet), mark(11, 7, Tone::Quiet)],
            vec![mark(2, 8, Tone::Quiet), mark(11, 13, Tone::Assistant)],
        ],
        ..frame()
    }
}

fn buffer_of(frame: &Frame, colour: bool) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("a test terminal");
    terminal
        .draw(|screen| paint(screen, frame, &look(colour)))
        .expect("it paints");
    terminal.backend().buffer().clone()
}

fn cell_of(buffer: &ratatui::buffer::Buffer, line: &str, column: u16) -> ratatui::buffer::Cell {
    let y = (0..24)
        .find(|&y| {
            (0..80)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .contains(line)
        })
        .unwrap_or_else(|| panic!("no line {line}"));
    buffer[(column, y)].clone()
}

/// The live word is blue, the ask state red and bold, and the ages dim in the terminal's own foreground.
#[test]
fn test_the_state_words_are_blue_dim_and_red_and_their_ages_dim() {
    let buffer = buffer_of(&toned(), true);
    // Rows are painted after a two-column mark.
    assert_eq!(cell_of(&buffer, "amber live", 2 + 6).fg, Color::Blue);
    assert_quiet(&cell_of(&buffer, "amber live", 2 + 11));
    assert_eq!(cell_of(&buffer, "amber live", 2).fg, Color::Reset);
    assert_quiet(&cell_of(&buffer, "brisk ended", 2 + 6));
    let ask = cell_of(&buffer, "cobalt ! ASK", 2 + 7);
    assert_eq!(ask.fg, Color::Red);
    assert!(ask.modifier.contains(Modifier::BOLD));
    assert_quiet(&cell_of(&buffer, "cobalt ! ASK", 2 + 13));
}

/// Quiet is the terminal's own foreground, dimmed: no fixed grey, which a
/// theme's bright black can make invisible.
fn assert_quiet(cell: &ratatui::buffer::Cell) {
    assert_eq!(cell.fg, Color::Reset);
    assert!(cell.modifier.contains(Modifier::DIM));
}

/// The asks cursor and option numbers are highlighted, and settled asks are dim.
#[test]
fn test_the_asks_cursor_and_numbers_are_highlighted_and_settled_asks_are_grey() {
    let buffer = buffer_of(&toned(), true);
    assert_eq!(cell_of(&buffer, "> ask-a", 0).fg, Color::Magenta);
    assert_eq!(cell_of(&buffer, "> ask-a", 2).fg, Color::Reset);
    assert_eq!(cell_of(&buffer, "1 allow-once", 4).fg, Color::Magenta);
    assert_quiet(&cell_of(&buffer, "ask-b answered", 4));
}

/// The confirmation prompt is bold.
#[test]
fn test_the_confirmation_prompt_is_bold() {
    let buffer = buffer_of(&toned(), true);
    assert!(cell_of(&buffer, "answer? [y/N]", 3)
        .modifier
        .contains(Modifier::BOLD));
}

/// Log entries are painted by kind: a dim clock, a bold user line, a yellow tool, a red fault and a dim lifecycle line.
#[test]
fn test_log_entries_are_painted_by_kind() {
    let buffer = buffer_of(&toned(), true);
    assert_quiet(&cell_of(&buffer, "01:01:01", 3));
    assert!(cell_of(&buffer, "user: hi", 12)
        .modifier
        .contains(Modifier::BOLD));
    assert_eq!(cell_of(&buffer, "tool Bash: make", 12).fg, Color::Yellow);
    assert_eq!(cell_of(&buffer, "(exit 2)", 12).fg, Color::Red);
    assert_quiet(&cell_of(&buffer, "01:01:04 started", 12));
}

/// The user's words are bold in the default foreground and the assistant's plain blue, and neither is dim.
#[test]
fn test_the_users_words_are_bold_in_the_default_foreground_and_the_assistants_plain_ansi_blue_neither_dim(
) {
    let buffer = buffer_of(&toned(), true);
    let user = cell_of(&buffer, "user: hi", 12);
    assert_eq!(user.fg, Color::Reset);
    assert!(user.modifier.contains(Modifier::BOLD));
    assert!(!user.modifier.contains(Modifier::DIM));
    let assistant = cell_of(&buffer, "assistant: ok", 12);
    assert_eq!(assistant.fg, Color::Blue);
    assert!(!assistant.modifier.contains(Modifier::BOLD));
    assert!(!assistant.modifier.contains(Modifier::DIM));
}

/// With colour off, the user and the assistant are told apart by weight alone.
#[test]
fn test_with_no_colour_the_user_and_the_assistant_differ_by_weight_alone() {
    let buffer = buffer_of(&toned(), false);
    let user = cell_of(&buffer, "user: hi", 12);
    let assistant = cell_of(&buffer, "assistant: ok", 12);
    assert!(user.modifier.contains(Modifier::BOLD));
    assert!(!assistant.modifier.contains(Modifier::BOLD));
    assert!(!user.modifier.contains(Modifier::DIM));
    assert!(!assistant.modifier.contains(Modifier::DIM));
}

/// With colour off, no tone sets a foreground or background colour, and the strong tones stay bold.
#[test]
fn test_with_no_colour_no_tone_is_painted_in_a_colour_and_the_strong_ones_stay_bold() {
    let buffer = buffer_of(&toned(), false);
    for y in 0..24 {
        for x in 0..80 {
            let cell = &buffer[(x, y)];
            assert_eq!(cell.fg, Color::Reset, "fg at {x},{y}");
            assert_eq!(cell.bg, Color::Reset, "bg at {x},{y}");
        }
    }
    assert!(cell_of(&buffer, "cobalt ! ASK", 2 + 7)
        .modifier
        .contains(Modifier::BOLD));
    assert!(cell_of(&buffer, "answer? [y/N]", 3)
        .modifier
        .contains(Modifier::BOLD));
}

/// The tone marks are display-only; the text seam says the same with or without them.
#[test]
fn test_the_marks_change_nothing_the_seam_says() {
    let marked = toned();
    let bare = Frame {
        status_marks: vec![],
        row_marks: vec![],
        ask_marks: vec![],
        log_marks: vec![],
        ..toned()
    };
    assert_eq!(marked.text(), bare.text());
}

fn last_line(frame: &Frame) -> String {
    row_at(frame, 23)
}

/// The screen's own rows of the bar, as painted at 80 columns, joined.
fn screen_row(frame: &Frame) -> String {
    let rows = bar_rows(scope_of(frame), frame.asks_waiting, 80).len() as u16;
    (24 - rows..23)
        .map(|y| row_at(frame, y))
        .collect::<Vec<_>>()
        .join("\n")
}

fn row_at(frame: &Frame, y: u16) -> String {
    let buffer = buffer_of(frame, true);
    (0..80)
        .map(|x| buffer[(x, y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Whichever pane has the focus, the bar shows its own hint rows above the single general row.
#[test]
fn test_the_bottom_bar_is_the_screens_own_rows_above_the_one_general_row() {
    for frame in [
        toned(),
        Frame {
            asks_focused: true,
            ..toned()
        },
        Frame {
            log_focused: true,
            ..toned()
        },
        Frame {
            details_open: true,
            details_title: "details of amber".to_string(),
            details: vec!["engine claude-code".to_string()],
            details_marks: vec![Vec::new()],
            ..toned()
        },
    ] {
        let (own, general) = (screen_row(&frame), last_line(&frame));
        assert!(
            general.contains("q quit") && general.contains("tab next pane"),
            "{general:?}"
        );
        assert!(
            !own.contains("q quit") && !own.contains("tab next pane"),
            "{own:?}"
        );
        assert!(!own.is_empty(), "the screen's own row is not blank");
    }
}

/// A pane's own hints stay off the general row, and the general hints stay off the pane's rows.
#[test]
fn test_a_screens_own_hint_is_not_on_the_general_row_and_the_reverse() {
    let table = toned();
    assert!(screen_row(&table).contains("m msg"));
    assert!(!last_line(&table).contains("m msg"));
    let log = Frame {
        log_focused: true,
        ..toned()
    };
    assert!(screen_row(&log).contains("pgup/pgdn"));
    assert!(!last_line(&log).contains("pgup"));
}

/// A pane's hint row too long for the terminal wraps onto more rows above the general row, without an ellipsis.
#[test]
fn test_a_screen_row_too_long_for_the_terminal_wraps_above_the_general_row() {
    let table = Frame {
        asks_waiting: true,
        asks_banner: None,
        ..toned()
    };
    let own = screen_row(&table);
    assert!(own.lines().count() > 1, "{own:?}");
    assert!(!own.contains('\u{2026}'), "{own:?}");
    assert!(last_line(&table).contains("q quit"));
}

/// At 80 columns every hint of every pane is painted in the bar.
#[test]
fn test_at_80_columns_every_hint_of_every_scope_is_painted() {
    use crate::bindings::{Scope, BINDINGS};
    let details = Frame {
        details_open: true,
        details_title: "details of amber".to_string(),
        details: vec!["engine claude-code".to_string()],
        details_marks: vec![Vec::new()],
        ..toned()
    };
    for (scope, frame) in [
        (Scope::Table, toned()),
        (
            Scope::Asks,
            Frame {
                asks_focused: true,
                asks_waiting: true,
                asks_banner: None,
                ..toned()
            },
        ),
        (
            Scope::Log,
            Frame {
                log_focused: true,
                ..toned()
            },
        ),
        (Scope::Details, details),
    ] {
        let frame = Frame {
            asks_waiting: true,
            asks_banner: None,
            ..frame
        };
        let bar = format!("{}\n{}", screen_row(&frame), last_line(&frame));
        for binding in BINDINGS
            .iter()
            .filter(|b| b.scope == scope || b.scope == Scope::General)
        {
            assert!(
                bar.contains(binding.hint),
                "{scope:?}: {:?} in {bar:?}",
                binding.hint
            );
        }
    }
}

/// The table's own row names the session keys and the bottom row names the general keys.
#[test]
fn test_the_screen_row_names_the_tables_session_keys_and_the_bottom_one_the_general_keys() {
    let own = screen_row(&toned());
    for key in ["enter details", "m msg", "c close", "x stop"] {
        assert!(own.contains(key), "{key} in {own:?}");
    }
    let general = last_line(&toned());
    for key in ["tab next pane", "q quit"] {
        assert!(general.contains(key), "{key} in {general:?}");
    }
}

/// When the asks pane has the focus the bar shows the asks keys and drops the table's filter hint.
#[test]
fn test_the_bottom_line_follows_the_focus_to_the_asks() {
    let line = screen_row(&Frame {
        asks_focused: true,
        ..toned()
    });
    assert!(
        line.contains("up/down ask") && line.contains("1-9 answer"),
        "{line:?}"
    );
    assert!(!line.contains("filter"), "{line:?}");
}

/// While the log has the focus the bar names its scrolling keys.
#[test]
fn test_the_bottom_line_names_the_scrolling_keys_while_the_log_has_the_focus() {
    let line = screen_row(&Frame {
        log_focused: true,
        ..toned()
    });
    for key in ["pgup/pgdn", "home", "end", "wheel scroll"] {
        assert!(line.contains(key), "{key} in {line:?}");
    }
}

/// The bar is drawn in the terminal's own foreground, and the text seam never says it.
#[test]
fn test_the_bottom_line_is_dim_and_the_seam_never_says_it() {
    let buffer = buffer_of(&toned(), true);
    assert_eq!(buffer[(2, 23)].fg, Color::Reset);
    assert!(!toned().text().contains("q quit"));
}

fn line_of(buffer: &ratatui::buffer::Buffer, needle: &str) -> String {
    (0..24)
        .map(|y| (0..80).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .find(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("no line {needle}"))
}

/// A section title is drawn as a rule across the pane instead of hyphens.
#[test]
fn test_a_section_title_is_a_rule_across_the_pane() {
    let buffer = buffer_of(&toned(), true);
    let asks = line_of(&buffer, "asks of brisk");
    assert!(
        asks.starts_with("\u{2500}\u{2500} asks of brisk \u{2500}"),
        "{asks:?}"
    );
    assert!(asks.ends_with('\u{2500}'), "{asks:?}");
    assert!(!asks.contains("---"), "{asks:?}");
    assert!(line_of(&buffer, "log of brisk").starts_with("\u{2500}\u{2500} log of brisk \u{2500}"));
}

/// A section title is bold within a rule that is not bold.
#[test]
fn test_the_title_is_bold_in_a_dim_rule() {
    let buffer = buffer_of(&toned(), true);
    let at = |text: &str, col| cell_of(&buffer, text, col);
    assert!(at("asks of brisk", 4).modifier.contains(Modifier::BOLD));
    assert_eq!(at("asks of brisk", 0).fg, Color::Reset);
    assert_eq!(at("asks of brisk", 79).fg, Color::Reset);
}

/// A terminal that is not UTF-8 gets a rule of ASCII hyphens.
#[test]
fn test_a_terminal_that_is_not_utf8_gets_a_rule_of_hyphens() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("a test terminal");
    let ascii = Look {
        utf8: false,
        ..look(true)
    };
    terminal
        .draw(|screen| paint(screen, &toned(), &ascii))
        .expect("it paints");
    let line = line_of(terminal.backend().buffer(), "asks of brisk");
    assert!(line.starts_with("--- asks of brisk -"), "{line:?}");
    assert!(line.is_ascii(), "{line:?}");
}

fn table(columns: &str, rows: &[&str]) -> Frame {
    Frame {
        columns: columns.to_string(),
        rows: rows.iter().map(|r| r.to_string()).collect(),
        row_marks: vec![vec![]; rows.len()],
        selected: None,
        ..frame()
    }
}

fn painted_rows(frame: &Frame, width: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, 24)).expect("a test terminal");
    terminal
        .draw(|screen| paint(screen, frame, &look(false)))
        .expect("it paints");
    let buffer = terminal.backend().buffer().clone();
    (0..24)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

const WITH: &str = "NAME   STATE AGENT    HARP";

/// A row wider than the terminal is cut to the terminal's width and ends in an ellipsis.
#[test]
fn test_a_row_wider_than_the_terminal_ends_in_an_ellipsis_in_its_last_column() {
    let lines = painted_rows(
        &table(
            WITH,
            &["amber  live  reviewer amber-quiet-heron-with-a-long-name"],
        ),
        40,
    );
    let row = lines
        .iter()
        .find(|l| l.contains("amber  live"))
        .expect("the row");
    assert_eq!(row.chars().count(), 40, "{row:?}");
    assert!(row.ends_with('\u{2026}'), "{row:?}");
    assert!(row.contains("reviewer amber-q"), "{row:?}");
}

/// A row that fits the terminal is left whole, with no ellipsis.
#[test]
fn test_a_row_that_fits_is_not_cut() {
    let lines = painted_rows(&table(WITH, &["amber live"]), 40);
    let row = lines
        .iter()
        .find(|l| l.contains("amber live"))
        .expect("the row");
    assert!(!row.contains('\u{2026}'), "{row:?}");
}

/// A wide icon counts as two columns when a row is cut, so the cut row fits the terminal exactly.
#[test]
fn test_a_wide_icon_is_counted_in_columns_when_the_row_is_cut() {
    let cut = super::fit(
        "amber  \u{270b} ASK 5s reviewer  claude amber-quiet-heron",
        30,
    );
    assert!(cut.ends_with('\u{2026}'), "{cut:?}");
    assert_eq!(
        ratatui::text::Span::raw(cut.as_str()).width(),
        30,
        "{cut:?}"
    );
}

fn empty_panes(selected: Option<usize>) -> Frame {
    Frame {
        asks: vec![],
        ask_marks: vec![],
        log: vec![],
        log_marks: vec![],
        selected,
        ..frame()
    }
}

/// A selected session with an empty log says so in dim words.
#[test]
fn test_an_empty_log_says_so_in_dim_words() {
    let buffer = buffer_of(&empty_panes(Some(1)), true);
    assert_eq!(cell_of(&buffer, "(nothing logged yet)", 3).fg, Color::Reset);
}

/// A selected session with no asks has no asks pane and nothing painted in its place: the one
/// rule of the reading pane is the log's, and its log pane is still shown.
#[test]
fn test_a_selected_session_with_no_asks_has_no_asks_pane() {
    let lines = painted_rows(&empty_panes(Some(1)), 80);
    assert!(lines.iter().all(|l| !l.contains("asks of")), "{lines:#?}");
    assert_eq!(
        lines.iter().filter(|l| l.starts_with('\u{2500}')).count(),
        1,
        "only the log's rule, no pane for the asks: {lines:#?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("log of brisk")),
        "{lines:#?}"
    );
}

/// The asks pane appears when an ask arrives for the selected session.
#[test]
fn test_the_asks_pane_appears_when_an_ask_arrives() {
    let none = empty_panes(Some(1));
    let arrived = Frame {
        asks: vec!["> ask-a Bash".to_string()],
        ask_marks: vec![vec![]],
        asks_waiting: true,
        asks_banner: None,
        ..empty_panes(Some(1))
    };
    let before = painted_rows(&none, 80);
    let after = painted_rows(&arrived, 80);
    assert!(before.iter().all(|l| !l.contains("asks of")), "{before:#?}");
    assert!(
        after.iter().any(|l| l.contains("asks of brisk")),
        "{after:#?}"
    );
    assert!(
        after.iter().any(|l| l.contains("> ask-a Bash")),
        "{after:#?}"
    );
}

/// The answer hint is on the table's hint row only while an ask waits.
#[test]
fn test_the_answer_hint_is_on_the_screen_row_only_while_an_ask_waits() {
    let none = Frame {
        asks_waiting: false,
        asks_banner: None,
        ..toned()
    };
    let waiting = Frame {
        asks_waiting: true,
        asks_banner: None,
        ..toned()
    };
    assert!(
        !screen_row(&none).contains("answer"),
        "{:?}",
        screen_row(&none)
    );
    assert!(
        screen_row(&waiting).contains("1-9 answer"),
        "{:?}",
        screen_row(&waiting)
    );
    assert!(!last_line(&waiting).contains("answer"));
}

/// The empty-log placeholder shows only when a session is selected.
#[test]
fn test_the_log_placeholder_is_said_in_the_pane_of_a_selected_session_only() {
    let lines = painted_rows(&empty_panes(None), 80);
    assert!(
        lines.iter().all(|l| !l.contains("nothing logged")),
        "{lines:#?}"
    );
}

/// The text seam writes the asks' lines, and only them, between the asks title and the log's
/// title: with none, the log's title follows the asks' directly, no placeholder between.
#[test]
fn test_the_seam_never_says_a_placeholder_for_the_asks() {
    let text = empty_panes(Some(1)).text();
    let lines: Vec<&str> = text.lines().collect();
    let asks = lines.iter().position(|l| l.contains("asks of")).unwrap();
    assert!(lines[asks + 1].contains("log of brisk"), "{lines:#?}");
    let asked = Frame {
        asks: vec!["> ask-a Bash".to_string()],
        ..empty_panes(Some(1))
    }
    .text();
    let lines: Vec<&str> = asked.lines().collect();
    let asks = lines.iter().position(|l| l.contains("asks of")).unwrap();
    assert_eq!(lines[asks + 1], "> ask-a Bash", "{lines:#?}");
    assert!(lines[asks + 2].contains("log of brisk"), "{lines:#?}");
}

/// The header counts the sessions in view.
#[test]
fn test_the_header_counts_the_sessions_in_view() {
    let lines = painted_rows(&frame(), 100);
    assert_eq!(
        lines[0],
        "ctxloom deck  2 sessions  scope: this project  filter: none  sort: tree"
    );
}

/// The header says how many sessions are asking, and a single session is singular.
#[test]
fn test_the_header_says_how_many_sessions_ask_and_a_lone_session_is_singular() {
    let one = Frame {
        rows: vec!["amber live".to_string()],
        row_marks: vec![vec![]],
        alerts: vec![0],
        ..frame()
    };
    let lines = painted_rows(&one, 100);
    assert!(
        lines[0].starts_with("ctxloom deck  1 session, 1 asking  scope:"),
        "{:?}",
        lines[0]
    );
}

/// The header's name is bold, its facts are dim and the asking count is red.
#[test]
fn test_the_header_is_bold_for_the_name_dim_for_the_facts_and_red_for_the_asking() {
    let one = Frame {
        alerts: vec![0],
        ..frame()
    };
    let buffer = buffer_of(&one, true);
    assert!(buffer[(0, 0)].modifier.contains(Modifier::BOLD));
    assert_eq!(buffer[(13, 0)].fg, Color::Reset);
    let at = (0..80)
        .find(|&x| {
            buffer[(x, 0)].symbol() == "a"
                && buffer[(x + 1, 0)].symbol() == "s"
                && buffer[(x + 2, 0)].symbol() == "k"
                && buffer[(x - 1, 0)].symbol() == " "
        })
        .expect("asking");
    assert_eq!(buffer[(at, 0)].fg, Color::Red);
}

/// The header paints the total of asks waiting once, in the asking tone,
/// whatever the rows say.
#[test]
fn test_the_header_paints_the_asks_waiting_total_once_in_red() {
    let waiting = Frame {
        header: "ctxloom deck  ! 3 asks waiting  scope: this project  filter: none  sort: tree"
            .to_string(),
        asks_banner: Some("! 3 asks waiting".to_string()),
        ..frame()
    };
    let lines = painted_rows(&waiting, 100);
    assert_eq!(
        lines[0],
        "ctxloom deck  2 sessions  ! 3 asks waiting  scope: this project  filter: none  sort: tree"
    );
    let buffer = buffer_of(&waiting, true);
    let at = (0..100)
        .find(|&x| buffer[(x, 0)].symbol() == "3")
        .expect("the total");
    assert_eq!(buffer[(at, 0)].fg, Color::Red);
}

/// The seam's header is the model's text alone, without the display's counts.
#[test]
fn test_the_seam_header_is_the_models_alone() {
    assert!(frame().text().starts_with("ctxloom deck  scope:"));
}

/// Project lines are drawn before their rows, and the selection marks a real row, not a project line.
#[test]
fn test_project_lines_are_drawn_before_their_rows_and_the_selection_is_a_real_row() {
    use crate::screen::Group;
    let grouped = Frame {
        columns: "NAME STATE".to_string(),
        rows: vec!["amber live".to_string(), "tidy live".to_string()],
        row_marks: vec![vec![]; 2],
        groups: vec![
            Group {
                before: 0,
                text: "  [api]".to_string(),
            },
            Group {
                before: 1,
                text: "  [web]".to_string(),
            },
        ],
        selected: Some(1),
        ..frame()
    };
    let lines = painted_rows(&grouped, 60);
    let at = |needle: &str| lines.iter().position(|l| l.contains(needle)).expect(needle);
    assert!(
        at("[api]") < at("amber live") && at("amber live") < at("[web]"),
        "{lines:#?}"
    );
    assert!(at("[web]") < at("tidy live"), "{lines:#?}");
    assert!(lines[at("tidy live")].starts_with("> tidy"), "{lines:#?}");
    assert!(!lines[at("[web]")].starts_with('>'), "{lines:#?}");
}

/// A project line is drawn bold in the default foreground.
#[test]
fn test_a_project_line_is_dim_and_bold() {
    use crate::screen::Group;
    let grouped = Frame {
        rows: vec!["amber live".to_string()],
        row_marks: vec![vec![]],
        groups: vec![Group {
            before: 0,
            text: "  [api]".to_string(),
        }],
        selected: None,
        ..frame()
    };
    let buffer = buffer_of(&grouped, true);
    let cell = cell_of(&buffer, "[api]", 3);
    assert_eq!(cell.fg, Color::Reset);
    assert!(cell.modifier.contains(Modifier::BOLD));
}

/// `frame` painted on a `width` x `height` terminal that stays, drawn
/// again at each of `sizes` in turn (a resize), the lines the last shows.
fn repainted(frame: &Frame, sizes: &[(u16, u16)]) -> Vec<String> {
    let (width, height) = sizes[0];
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
    for &(width, height) in sizes {
        terminal.backend_mut().resize(width, height);
        terminal
            .draw(|screen| paint(screen, frame, &look(true)))
            .expect("it paints");
    }
    let buffer = terminal.backend().buffer().clone();
    let (width, height) = *sizes.last().expect("a size");
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// Painting at any terminal size never panics and never draws past the terminal's width or height.
#[test]
fn test_painting_at_any_size_never_panics_and_never_overflows_the_terminal() {
    let mut asking = frame();
    asking.status = vec!["filter: ".to_string(), "second status line".to_string()];
    asking.asks = vec!["  1 allow-once".to_string(); 6];
    asking.alerts = vec![1];
    for width in 0..=60 {
        for height in 0..=30 {
            let lines = repainted(&asking, &[(width, height)]);
            assert_eq!(lines.len(), usize::from(height));
            for line in &lines {
                assert!(
                    line.chars().count() <= usize::from(width),
                    "{width}x{height}: {line:?}"
                );
            }
        }
    }
}

/// A terminal resized and then returned to a size paints what it painted at that size before.
#[test]
fn test_a_terminal_resized_and_back_paints_what_it_painted_at_that_size_before() {
    let wide = repainted(&frame(), &[(80, 24)]);
    let there_and_back = repainted(&frame(), &[(80, 24), (30, 8), (120, 40), (80, 24)]);
    assert_eq!(there_and_back, wide);
}

/// A terminal below the 40x10 minimum shows one line saying so.
#[test]
fn test_a_terminal_smaller_than_the_minimum_shows_one_line_saying_so() {
    let lines = repainted(&frame(), &[(80, 24), (39, 10)]);
    let said: Vec<&String> = lines.iter().filter(|l| !l.is_empty()).collect();
    assert_eq!(said.len(), 1, "{lines:#?}");
    assert_eq!(said[0], "terminal too small (needs 40x10)");
    let lines = repainted(&frame(), &[(80, 24), (40, 9)]);
    assert!(
        lines
            .iter()
            .any(|l| l == "terminal too small (needs 40x10)"),
        "{lines:#?}"
    );
}

/// A terminal at exactly the minimum size paints the whole screen.
#[test]
fn test_the_minimum_size_is_painted_whole() {
    let lines = repainted(&frame(), &[(40, 10)]);
    assert!(!lines.iter().any(|l| l.contains("too small")), "{lines:#?}");
    assert!(lines.iter().any(|l| l.contains("brisk live")), "{lines:#?}");
}

/// The too-small message is itself cut to a terminal narrower than it.
#[test]
fn test_a_message_wider_than_the_terminal_is_cut_to_it() {
    let lines = repainted(&frame(), &[(20, 5)]);
    assert_eq!(lines[0].chars().count(), 20, "{lines:#?}");
    assert!(lines[0].starts_with("terminal too small"), "{lines:#?}");
}

fn painted_asks(asks: Vec<String>, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
    let frame = Frame { asks, ..frame() };
    terminal
        .draw(|screen| paint(screen, &frame, &look(true)))
        .expect("it paints");
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// A long ask line is wrapped onto more lines and not cut at the edge, so no word is lost.
#[test]
fn test_a_long_line_of_an_ask_is_wrapped_and_not_cut_at_the_terminals_edge() {
    let long = format!("    {}", "word ".repeat(30));
    let lines = painted_asks(vec!["> ask-a Bash".to_string(), long], 40, 40);
    let kept: String = lines.concat();
    assert_eq!(kept.matches("word").count(), 30, "{lines:#?}");
}

/// An ask taller than its pane ends with a marker naming the lines hidden, and the log pane is still shown.
#[test]
fn test_an_ask_taller_than_the_pane_ends_with_a_marker_naming_the_lines_hidden() {
    let asks: Vec<String> = (0..60).map(|n| format!("    input {n}")).collect();
    let lines = painted_asks(asks, 60, 24);
    let marker = lines
        .iter()
        .find(|l| l.contains(" more lines)"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(marker.trim_start().starts_with('\u{2026}'), "{marker}");
    assert!(
        lines.iter().any(|l| l.contains("log of brisk")),
        "{lines:#?}"
    );
}

/// The hint rows name the details key and the two title keys.
#[test]
fn test_the_footer_names_the_details_key_and_the_title_keys_within_a_narrow_terminal() {
    let above = screen_row(&toned());
    for key in ["enter details", "t set title", "g auto-title"] {
        assert!(above.contains(key), "{key} in {above:?}");
    }
}

/// With the details open the bar names Esc and the agent-description key, and closed details do not.
#[test]
fn test_with_the_details_open_the_bottom_line_names_esc() {
    let open = Frame {
        details_open: true,
        details_title: "details of amber".to_string(),
        details: vec!["engine claude-code".to_string()],
        details_marks: vec![Vec::new()],
        ..toned()
    };
    let own = screen_row(&open);
    assert!(own.contains("esc back to log"), "{own:?}");
    assert!(own.contains("a agent desc"), "{own:?}");
    assert!(last_line(&open).contains("q quit"));
    let own = screen_row(&toned());
    assert!(!own.contains("esc back"), "{own:?}");
}

/// Every named terminal key maps to the screen's matching key.
#[test]
fn test_every_named_terminal_key_is_the_screens() {
    let none = KeyModifiers::NONE;
    for (code, key) in [
        (KeyCode::Up, Key::Up),
        (KeyCode::Tab, Key::Tab),
        (KeyCode::Enter, Key::Enter),
        (KeyCode::Backspace, Key::Backspace),
        (KeyCode::Esc, Key::Esc),
        (KeyCode::PageUp, Key::PageUp),
        (KeyCode::PageDown, Key::PageDown),
        (KeyCode::Home, Key::Home),
        (KeyCode::End, Key::End),
    ] {
        assert_eq!(named(code, none), Some(key.clone()), "{key:?}");
    }
}

fn mouse(kind: crossterm::event::MouseEventKind) -> crossterm::event::Event {
    crossterm::event::Event::Mouse(crossterm::event::MouseEvent {
        kind,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    })
}

fn key_event(kind: crossterm::event::KeyEventKind) -> crossterm::event::Event {
    crossterm::event::Event::Key(crossterm::event::KeyEvent::new_with_kind(
        KeyCode::Up,
        KeyModifiers::NONE,
        kind,
    ))
}

fn said(input: Option<crate::screen_run::Input>) -> String {
    format!("{input:?}")
}

/// A terminal event is a key press, a wheel notch or a resize and nothing else; releases, mouse moves and focus changes are ignored.
#[test]
fn test_a_terminal_event_is_a_key_a_wheel_notch_or_a_resize_and_nothing_else() {
    use crossterm::event::{Event, KeyEventKind, MouseEventKind};
    assert_eq!(
        said(input_of(key_event(KeyEventKind::Press))),
        "Some(Key(Up))"
    );
    assert_eq!(
        said(input_of(key_event(KeyEventKind::Repeat))),
        "Some(Key(Up))"
    );
    assert_eq!(said(input_of(key_event(KeyEventKind::Release))), "None");
    assert_eq!(
        said(input_of(mouse(MouseEventKind::ScrollUp))),
        "Some(Key(WheelUp))"
    );
    assert_eq!(
        said(input_of(mouse(MouseEventKind::ScrollDown))),
        "Some(Key(WheelDown))"
    );
    assert_eq!(said(input_of(mouse(MouseEventKind::Moved))), "None");
    assert_eq!(
        said(input_of(Event::Resize(120, 40))),
        "Some(Resize(120, 40))"
    );
    assert_eq!(said(input_of(Event::FocusGained)), "None");
    // A key the screen has no name for is none.
    let unnamed = Event::Key(crossterm::event::KeyEvent::new(
        KeyCode::F(5),
        KeyModifiers::NONE,
    ));
    assert_eq!(said(input_of(unnamed)), "None");
}

/// Wrapping leaves text that fits and cuts a word longer than a line.
#[test]
fn test_wrap_leaves_text_that_fits_and_cuts_a_word_longer_than_the_line() {
    assert_eq!(wrap("abcde", 5), ["abcde"]);
    // textwrap cuts a word wider than a line at the continuation width, the
    // first piece included: "abc", not "abcde".
    assert_eq!(wrap("abcdefghij", 5), ["abc", "  def", "  ghi", "  j"]);
}

/// Wrapping breaks at a space past the indent and indents each continuation line.
#[test]
fn test_wrap_breaks_at_a_space_past_the_indent_and_indents_each_line_after_the_first() {
    assert_eq!(
        wrap("  ab cd ef gh", 6),
        ["  ab", "    cd", "    ef", "    gh"]
    );
}

/// Wrapping an empty line gives one empty line.
#[test]
fn test_wrap_of_an_empty_line_is_one_empty_line() {
    assert_eq!(wrap("", 5), [""]);
}

/// Wrapping counts a wide character as two columns, so no line exceeds the width.
#[test]
fn test_wrap_counts_a_wide_character_as_two_columns() {
    // Each of these is two columns, so each line holds at most the width in
    // columns; the word is cut at the continuation width (four columns), the
    // first piece included.
    let lines = wrap("\u{4e00}\u{4e8c}\u{4e09}\u{56db}", 6);
    assert_eq!(lines, ["\u{4e00}\u{4e8c}", "  \u{4e09}\u{56db}"]);
    assert!(lines.iter().all(|l| columns_of(l) <= 6), "{lines:?}");
}

/// Wrapping keeps every word, and no line is wider than the width.
#[test]
fn test_wrap_keeps_every_word_and_no_line_is_wider_than_the_width() {
    let text = format!("    {}", "word ".repeat(30));
    let lines = wrap(&text, 40);
    assert_eq!(lines.concat().matches("word").count(), 30, "{lines:#?}");
    assert!(lines.iter().all(|l| columns_of(l) <= 40), "{lines:#?}");
    assert!(
        lines[1..].iter().all(|l| l.starts_with("      ")),
        "{lines:#?}"
    );
}

/// The count in an ask's hidden-lines marker plus the lines shown equals the whole ask.
#[test]
fn test_an_ask_taller_than_the_pane_counts_exactly_the_lines_it_hides() {
    let asks: Vec<String> = (0..60).map(|n| format!("    input {n}")).collect();
    let lines = painted_asks(asks, 60, 24);
    let shown = lines.iter().filter(|l| l.contains("input ")).count();
    let marker = lines
        .iter()
        .find(|l| l.contains(" more lines)"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    let hidden: usize = marker
        .split('(')
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{marker}"));
    assert_eq!(shown + hidden, 60, "{lines:#?}");
}

/// A plain `c` is a letter key; only Control-C quits.
#[test]
fn test_a_plain_c_is_a_letter_and_only_control_c_quits() {
    assert_eq!(
        named(KeyCode::Char('c'), KeyModifiers::NONE),
        Some(Key::Char('c'))
    );
}

/// A table taller than its pane keeps its column header and scrolls to keep the selected row in view.
#[test]
fn test_a_table_taller_than_its_pane_keeps_its_header_and_scrolls_to_the_selected_row() {
    let names: Vec<String> = (0..30).map(|n| format!("row{n:02} live")).collect();
    let rows: Vec<&str> = names.iter().map(String::as_str).collect();
    let tall = Frame {
        selected: Some(29),
        ..table("NAME STATE", &rows)
    };
    let lines = painted_rows(&tall, 60);
    let header = lines.iter().position(|l| l.contains("NAME STATE")).unwrap();
    assert!(lines[header + 1].contains("row22"), "{lines:#?}");
    assert!(lines.iter().any(|l| l.starts_with("> row29")), "{lines:#?}");
}

/// A selected session that has asks shows them under the asks rule and nothing else there: the
/// line after the rule is the ask, and the log's rule follows it.
#[test]
fn test_a_selected_session_with_asks_shows_no_empty_placeholder() {
    let asked = Frame {
        asks: vec!["> ask-a Bash".to_string()],
        ..empty_panes(Some(1))
    };
    let lines = painted_rows(&asked, 80);
    let rule = lines.iter().position(|l| l.contains("asks of")).unwrap();
    assert!(lines[rule + 1].contains("> ask-a Bash"), "{lines:#?}");
    assert!(lines[rule + 2].contains("log of brisk"), "{lines:#?}");
}
