//! The terminal form of the screen: the frame painted with ratatui on the
//! alternate screen, keys read with crossterm. It paints the lines the
//! model's [`Frame`] holds and decides nothing; the model and the loop
//! are `screen` and `screen_run`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseEventKind,
};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::DefaultTerminal;

use crate::run::Failure;
use crate::screen::{too_small, Frame, Key, Mark, Tone};
use crate::screen_run::{drawing, Display, Input};

/// How long a key read waits before it looks at whether it is to stop.
const LOOK: Duration = Duration::from_millis(100);

/// A terminal taken for the screen: raw mode and the alternate screen, let
/// go when it is dropped, however the screen ended.
pub struct Tui {
    terminal: DefaultTerminal,
    look: Look,
}

/// How the display looks on this terminal, each part decided from the
/// caller's environment: colour ([`colour_wanted`]) and the icon of the ask
/// state ([`utf8_wanted`]). The default is plain: no colour, ASCII.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub colour: bool,
    pub utf8: bool,
    /// Seconds the screen's clock runs ahead of the system's: zero, but for
    /// a test-support build's scenario.
    pub ahead: i64,
}

impl Look {
    /// The look `var` (the caller's environment) allows.
    pub fn of(var: impl Fn(&str) -> Option<String>) -> Look {
        Look {
            colour: colour_wanted(&var),
            utf8: utf8_wanted(&var),
            ahead: 0,
        }
    }
}

/// Whether the terminal draws UTF-8: the first of `LC_ALL`, `LC_CTYPE` and
/// `LANG` that is set non-empty decides, by naming UTF-8 (`UTF-8`, `utf8`,
/// any case).
pub fn utf8_wanted(var: impl Fn(&str) -> Option<String>) -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| var(name).filter(|value| !value.is_empty()))
        .is_some_and(|locale| {
            let locale = locale.to_lowercase();
            locale.contains("utf-8") || locale.contains("utf8")
        })
}

/// Whether the terminal is to be painted in colour: not when `NO_COLOR` is
/// set to anything (no-color.org: a non-empty value), and not when `TERM`
/// is unset or `dumb`, which have none. `var` reads the caller's
/// environment (the driving edge reads none itself).
pub fn colour_wanted(var: impl Fn(&str) -> Option<String>) -> bool {
    if var("NO_COLOR").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    var("TERM").is_some_and(|term| !term.is_empty() && term != "dumb")
}

impl Tui {
    /// Take the terminal over, looking as `look` says.
    pub fn take(look: Look) -> Result<Tui, Failure> {
        let terminal = ratatui::try_init().map_err(|e| drawing(&e))?;
        // The wheel scrolls the log.
        crossterm::execute!(std::io::stdout(), EnableMouseCapture).map_err(|e| drawing(&e))?;
        Ok(Tui { terminal, look })
    }
}

impl Drop for Tui {
    // Puts the person's terminal back; nothing a unit test can observe.
    #[cfg_attr(test, mutants::skip)]
    fn drop(&mut self) {
        let _ = crossterm::execute!(std::io::stdout(), DisableMouseCapture);
        ratatui::restore();
    }
}

impl Display for Tui {
    // Needs a Tui, which owns the real terminal (ratatui::try_init); a unit
    // test has none to make. The look it reads is tested through Look.
    #[cfg_attr(test, mutants::skip)]
    fn icon(&self) -> &'static str {
        match self.look.utf8 {
            true => crate::screen::ICON_UTF8,
            false => crate::screen::ICON_ASCII,
        }
    }

    // As `icon`: a Tui owns the real terminal.
    #[cfg_attr(test, mutants::skip)]
    fn fault_icon(&self) -> &'static str {
        match self.look.utf8 {
            true => crate::screen::FAULT_UTF8,
            false => crate::screen::FAULT_ASCII,
        }
    }

    // The size of the real terminal, which a unit test has none of.
    #[cfg_attr(test, mutants::skip)]
    fn size(&self) -> Option<(u16, u16)> {
        self.terminal
            .size()
            .ok()
            .map(|size| (size.width, size.height))
    }

    // Draws on the real terminal; what it paints is `paint`'s, tested on a
    // test backend.
    #[cfg_attr(test, mutants::skip)]
    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        if frame.bell {
            // BEL on the person's terminal, ahead of the frame it is for.
            let mut out = std::io::stdout();
            out.write_all(b"\x07")
                .and_then(|()| out.flush())
                .map_err(|e| drawing(&e))?;
        }
        let look = self.look;
        self.terminal
            .draw(|screen| paint(screen, frame, &look))
            .map(|_| ())
            .map_err(|e| drawing(&e))
    }
}

/// The reading pane: the asks keep their place; the log takes what is left
/// and shows its newest lines.
fn paint_pane(
    screen: &mut ratatui::Frame<'_>,
    frame: &Frame,
    look: &Look,
    pane: ratatui::layout::Rect,
) {
    let colour = look.colour;
    let marks_of = |all: &'_ Vec<Vec<Mark>>, at: usize| all.get(at).cloned().unwrap_or_default();
    let width = usize::from(pane.width).max(1);
    if frame.details_open {
        // The details take the whole pane: the asks and the log are behind
        // them until Esc.
        let mut lines = vec![rule(&frame.details_title, pane.width, look)];
        for (at, line) in frame.details.iter().enumerate() {
            let mut pieces = wrap(line, width).into_iter();
            if let Some(first) = pieces.next() {
                lines.push(toned(
                    &first,
                    &marks_of(&frame.details_marks, at),
                    Style::default(),
                    colour,
                ));
            }
            lines.extend(pieces.map(Line::raw));
        }
        screen.render_widget(Paragraph::new(lines), pane);
        return;
    }
    // A long line of an ask wraps under itself, and an ask taller than its
    // share of the pane ends with the count of what is hidden.
    let mut wrapped: Vec<(String, Vec<Mark>)> = Vec::new();
    for (at, line) in frame.asks.iter().enumerate() {
        let marks = marks_of(&frame.ask_marks, at);
        // Only the indented lines (an input's body) wrap; an ask's own line
        // stays one, cut at the edge, so the state in front of its excerpt is
        // what stays in view.
        let mut pieces = match line.starts_with("    ") {
            true => wrap(line, width),
            false => vec![line.clone()],
        }
        .into_iter();
        if let Some(first) = pieces.next() {
            wrapped.push((first, marks));
        }
        wrapped.extend(pieces.map(|piece| (piece, Vec::new())));
    }
    let asks_lines = wrapped.len().max(usize::from(frame.selected.is_some()));
    let asks_height = (1 + asks_lines)
        .min(usize::from(pane.height) * 2 / 3)
        .max(1) as u16;
    let [asks_area, log_area] =
        Layout::vertical([Constraint::Length(asks_height), Constraint::Min(1)]).areas(pane);
    let room = usize::from(asks_height).saturating_sub(1);
    if wrapped.len() > room && room > 0 {
        let hidden = wrapped.len() - (room - 1);
        wrapped.truncate(room - 1);
        wrapped.push((format!("    \u{2026} ({hidden} more lines)"), Vec::new()));
    }
    let mut asks = vec![rule(&frame.asks_title, asks_area.width, look)];
    for (line, marks) in &wrapped {
        asks.push(toned(line, marks, Style::default(), colour));
    }
    if frame.asks.is_empty() && frame.selected.is_some() {
        asks.push(Line::styled("  (no asks)", style_of(Tone::Quiet, colour)));
    }
    screen.render_widget(Paragraph::new(asks), asks_area);
    let mut log = vec![rule(&frame.log_title, log_area.width, look)];
    let room = usize::from(log_area.height).saturating_sub(1);
    let hidden = frame.log.len().saturating_sub(room);
    for (at, line) in frame.log.iter().enumerate().skip(hidden) {
        log.push(toned(
            line,
            &marks_of(&frame.log_marks, at),
            Style::default(),
            colour,
        ));
    }
    if frame.log.is_empty() && frame.selected.is_some() {
        log.push(Line::styled(
            "  (nothing logged yet)",
            style_of(Tone::Quiet, colour),
        ));
    }
    screen.render_widget(Paragraph::new(log), log_area);
}

/// How a tone looks: a colour where `colour`, else only a weight, so a plain
/// terminal still tells the strong from the quiet.
///
/// Every colour is one of the terminal's 16 ANSI names or its own default
/// foreground (`Color::Reset`), so each follows the user's theme on a dark
/// and a light background alike; no fixed 256 or truecolour value is used.
/// The user's words are the default foreground in bold, the assistant's
/// ANSI blue, a tool call's yellow; red is kept for what needs the person
/// (a waiting ask) or went wrong (a fault); blue is a live session (the table's state cell; the assistant's log words are the same blue, in another pane); the
/// quiet and the ended are the default foreground dimmed, never a grey of
/// the palette (a theme's bright black can vanish into its background).
/// Colour is never the only cue: each tone also differs in weight or in its
/// words, which is all that is left under `NO_COLOR`.
fn style_of(tone: Tone, colour: bool) -> Style {
    let (fg, weight) = match tone {
        Tone::Live => (Color::Blue, Modifier::empty()),
        Tone::Ended | Tone::Quiet => (Color::Reset, Modifier::DIM),
        Tone::Ask => (Color::Red, Modifier::BOLD),
        Tone::Strong => (Color::Reset, Modifier::BOLD),
        Tone::User => (Color::Reset, Modifier::BOLD),
        Tone::Assistant => (Color::Blue, Modifier::empty()),
        Tone::Tool => (Color::Yellow, Modifier::empty()),
        Tone::Fault => (Color::Red, Modifier::empty()),
        Tone::Cursor => (Color::Magenta, Modifier::BOLD),
    };
    let style = Style::default().add_modifier(weight);
    match colour && fg != Color::Reset {
        true => style.fg(fg),
        false => style,
    }
}

/// `text` as a line, each of its `marks` in its tone over `base`.
fn toned(text: &str, marks: &[Mark], base: Style, colour: bool) -> Line<'static> {
    let chars: Vec<char> = text.chars().collect();
    let mut tones: Vec<Option<Tone>> = vec![None; chars.len()];
    for mark in marks {
        for slot in tones.iter_mut().skip(mark.at).take(mark.len) {
            *slot = Some(mark.tone);
        }
    }
    let mut spans = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let tone = tones[start];
        let mut end = start;
        while end < chars.len() && tones[end] == tone {
            end += 1;
        }
        let style = match tone {
            Some(tone) => base.patch(style_of(tone, colour)),
            None => base,
        };
        let piece: String = chars[start..end].iter().collect();
        spans.push(Span::styled(piece, style));
        start = end;
    }
    Line::from(spans)
}

/// `frame` on `screen` (in colour when `colour`): the header and status, the table above and the
/// reading pane below, its newest log lines kept in view.
fn paint(screen: &mut ratatui::Frame<'_>, frame: &Frame, look: &Look) {
    let area = screen.area();
    // The size is the terminal's now, not the model's last told: a resize
    // the model has not heard of yet is still drawn right.
    if let Some(said) = too_small(area.width, area.height) {
        let line = fit(&said, usize::from(area.width));
        screen.render_widget(Paragraph::new(line), area);
        return;
    }
    let colour = look.colour;
    let marks_of = |all: &'_ Vec<Vec<Mark>>, at: usize| all.get(at).cloned().unwrap_or_default();
    let top = (frame.rows.len() + frame.groups.len() + 2)
        .min(usize::from(screen.area().height) * 2 / 5) as u16;
    let [header, table, pane, help] = Layout::vertical([
        Constraint::Length(1 + frame.status.len() as u16),
        Constraint::Length(top.max(2)),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .areas(screen.area());
    let mut head = vec![header_of(frame, colour)];
    for (at, line) in frame.status.iter().enumerate() {
        head.push(toned(
            line,
            &marks_of(&frame.status_marks, at),
            Style::default(),
            colour,
        ));
    }
    screen.render_widget(Paragraph::new(head), header);

    let (columns, shown_rows) = (&frame.columns, &frame.rows);
    let width = usize::from(table.width);
    let mut rows = vec![Line::styled(
        fit(&format!("  {columns}"), width),
        Style::default().add_modifier(Modifier::UNDERLINED),
    )];
    let mut chosen_line = 0;
    for (at, row) in shown_rows.iter().enumerate() {
        for group in frame.groups.iter().filter(|group| group.before == at) {
            rows.push(Line::styled(
                fit(&group.text, width),
                style_of(Tone::Quiet, colour).add_modifier(Modifier::BOLD),
            ));
        }
        let chosen = frame.selected == Some(at);
        if chosen {
            chosen_line = rows.len();
        }
        let mut style = match chosen {
            true => Style::default().add_modifier(Modifier::REVERSED),
            false => Style::default(),
        };
        if frame.alerts.contains(&at) {
            // Bold always, so the row stands out where there is no colour.
            style = style.add_modifier(Modifier::BOLD);
            if colour {
                style = style.fg(Color::Red);
            }
        }
        let mark = if chosen { "> " } else { "  " };
        // The chosen row is reversed whole: its tones would only muddy it.
        let marks = match chosen {
            true => Vec::new(),
            false => marks_of(&frame.row_marks, at)
                .into_iter()
                .map(|m| Mark { at: m.at + 2, ..m })
                .collect(),
        };
        rows.push(toned(
            &fit(&format!("{mark}{row}"), width),
            &marks,
            style,
            colour,
        ));
    }
    let kept = usize::from(table.height).saturating_sub(1);
    let skip = chosen_line.saturating_sub(kept);
    let shown: Vec<Line> = rows
        .into_iter()
        .enumerate()
        .filter(|(at, _)| *at == 0 || *at > skip)
        .map(|(_, line)| line)
        .collect();
    screen.render_widget(Paragraph::new(shown), table);

    paint_pane(screen, frame, look, pane);
    screen.render_widget(
        Paragraph::new(vec![
            Line::styled(
                session_keys_of(frame.asks_focused, frame.log_focused),
                style_of(Tone::Quiet, colour),
            ),
            Line::styled(help_of(frame), style_of(Tone::Quiet, colour)),
        ]),
        help,
    );
}

/// How many terminal columns `text` takes: a wide character is two.
fn columns_of(text: &str) -> usize {
    Span::raw(text).width()
}

/// `text` cut to `width` columns, an ellipsis in the last one where it is cut.
fn fit(text: &str, width: usize) -> String {
    if columns_of(text) <= width {
        return text.to_string();
    }
    let mut kept = String::new();
    for c in text.chars() {
        if columns_of(&kept) + columns_of(&c.to_string()) + 1 > width {
            break;
        }
        kept.push(c);
    }
    kept.push('\u{2026}');
    kept
}

/// `text` cut into lines of at most `width` columns; those after the first
/// are indented as the first is, plus two.
fn wrap(text: &str, width: usize) -> Vec<String> {
    if columns_of(text) <= width {
        return vec![text.to_string()];
    }
    let indent = " ".repeat(text.chars().take_while(|c| *c == ' ').count() + 2);
    let room = width.saturating_sub(indent.len()).max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for c in text.chars() {
        let limit = if lines.is_empty() {
            width
        } else {
            room + indent.len()
        };
        if columns_of(&line) + columns_of(&c.to_string()) > limit {
            // Break at the last space past the indent where there is one,
            // else in the word.
            let at = line
                .char_indices()
                .rev()
                .find(|(at, ch)| *ch == ' ' && *at > indent.len())
                .map(|(at, _)| at);
            let carried = match at {
                Some(at) => {
                    let rest = line[at + 1..].to_string();
                    line.truncate(at);
                    rest
                }
                None => String::new(),
            };
            lines.push(std::mem::take(&mut line));
            line.push_str(&indent);
            line.push_str(&carried);
        }
        line.push(c);
    }
    lines.push(line);
    lines
}

/// The header: the screen's name bold, then how many sessions are in view
/// and how many of them ask, then the scope, filter and sort the model says.
fn header_of(frame: &Frame, colour: bool) -> Line<'static> {
    let quiet = style_of(Tone::Quiet, colour);
    let Some(rest) = frame.header.strip_prefix("ctxloom top") else {
        return Line::styled(
            frame.header.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        );
    };
    let sessions = frame.rows.len();
    let counted = format!(
        "  {sessions} {}",
        if sessions == 1 { "session" } else { "sessions" }
    );
    let mut spans = vec![
        Span::styled("ctxloom top", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(counted, quiet),
    ];
    if !frame.alerts.is_empty() {
        spans.push(Span::styled(
            format!(", {} asking", frame.alerts.len()),
            style_of(Tone::Ask, colour),
        ));
    }
    spans.push(Span::styled(rest.to_string(), quiet));
    Line::from(spans)
}

/// A section's title as a rule across `width` columns, the title bold in
/// it: `── asks of brisk ────`, `--- asks of brisk ----` where the terminal
/// is not UTF-8. The model's titles keep their `--- ` for the seam.
fn rule(title: &str, width: u16, look: &Look) -> Line<'static> {
    let (lead, bar) = match look.utf8 {
        true => ("\u{2500}\u{2500} ", "\u{2500}"),
        false => ("--- ", "-"),
    };
    let body = title.strip_prefix("--- ").unwrap_or(title);
    let used = lead.chars().count() + body.chars().count() + 1;
    let tail = format!(" {}", bar.repeat(usize::from(width).saturating_sub(used)));
    let quiet = style_of(Tone::Quiet, look.colour);
    Line::from(vec![
        Span::styled(lead, quiet),
        Span::styled(
            body.to_string(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(tail, quiet),
    ])
}

/// The keys that act on the selected session, said above the bottom line
/// while the table has the focus.
fn session_keys_of(asks_focused: bool, log_focused: bool) -> &'static str {
    match asks_focused || log_focused {
        true => "",
        false => " enter/d details  m message  t title  g retitle  c close  x stop  (c, x ask)",
    }
}

/// The keys the screen answers to, as the bottom line says them: those of
/// the details while they are open, the table, or the asks while they have
/// the focus.
fn help_of(frame: &Frame) -> &'static str {
    if frame.details_open {
        return " esc back to log  a agent description  up/down select  q quit";
    }
    match (frame.asks_focused, frame.log_focused) {
        (_, true) => " pgup/pgdn page  home oldest  end newest  wheel scroll  tab table  q quit",
        (true, false) => " up/down ask  1-9 answer  tab log  q quit",
        (false, false) => {
            " up/down select tab asks 1-9 answer f filter s sort r reverse e ended q quit"
        }
    }
}

/// The keys of the terminal, read on a thread of their own until `stop`.
// Blocks on the real terminal's events; what it makes of one is `input_of`'s.
#[cfg_attr(test, mutants::skip)]
pub fn keys(stop: &Arc<AtomicBool>) -> Receiver<Input> {
    let (send, keys) = channel();
    let stop = Arc::clone(stop);
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            match event::poll(LOOK) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => return,
            }
            let Ok(event) = event::read() else { continue };
            let Some(input) = input_of(event) else {
                continue;
            };
            if send.send(input).is_err() {
                return;
            }
        }
    });
    keys
}

/// What a terminal's event tells the screen: a key (not its release), a notch
/// of the wheel or a resize; none for anything else.
fn input_of(event: Event) -> Option<Input> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => {
            named(key.code, key.modifiers).map(Input::Key)
        }
        Event::Mouse(mouse) => match mouse.kind {
            MouseEventKind::ScrollUp => Some(Input::Key(Key::WheelUp)),
            MouseEventKind::ScrollDown => Some(Input::Key(Key::WheelDown)),
            _ => None,
        },
        Event::Resize(width, height) => Some(Input::Resize(width, height)),
        _ => None,
    }
}

/// The screen's key for a terminal's.
fn named(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => Key::Char('q'),
        KeyCode::Char(c) => match c.to_digit(10) {
            Some(n @ 1..=9) => Key::Digit(n as u8),
            _ => Key::Char(c),
        },
        KeyCode::Down => Key::Down,
        KeyCode::Up => Key::Up,
        KeyCode::Tab => Key::Tab,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Esc => Key::Esc,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "tui.test.rs"]
mod tests;
