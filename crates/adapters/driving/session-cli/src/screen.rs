//! `ctxloom deck`'s screen as a model: what the watch said, what the person
//! selected, filtered and sorted, and the FRAME those make. The frame is the
//! one thing drawn: the text seam writes it as plain lines, and the terminal
//! UI paints the same lines with ratatui, so what a test reads is what the
//! person sees.
//!
//! Pure: events and keys in, [`Effect`]s out; the daemon, the terminal and
//! the clock are the driver's.

use std::collections::{BTreeMap, BTreeSet};

use daemon_proto::v1;

use crate::deck::Sort;
use crate::log_text::{text_of, tone_of, Of};

/// How many settled asks the asks section keeps in view under the waiting ones.
const SETTLED_SHOWN: usize = 3;

/// How many lines of the selected ask's input the model says before it ends
/// with the count of those left; the display clips further to its pane.
const INPUT_LINES: usize = 30;

/// How many log entries a page moves where the terminal's size is not told.
const LOG_PAGE: usize = 8;

/// `text` as one line of a terminal: a control character (a newline, a tab,
/// an escape) is a space, so no text of an answer can move the cursor or
/// leave its line.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// What the status line says while no daemon serves.
pub const WAITING: &str = "waiting for a ctxloom daemon";

/// The icon before `ASK`, the state of a row an ask waits on, on a UTF-8
/// terminal: a raised hand, two columns wide (owner ruling 2026-11-24).
pub const ICON_UTF8: &str = "\u{270b}";
/// The icon where the terminal is not UTF-8, and in the text seam.
pub const ICON_ASCII: &str = "!";
/// The glyph that leads a fault's log line, on a UTF-8 terminal.
pub const FAULT_UTF8: &str = "\u{2717}";
/// The glyph that leads a fault's log line where the terminal is not UTF-8,
/// and in the text seam.
pub const FAULT_ASCII: &str = "x";

/// The table's header row, the columns in order.
pub const HEADER: [&str; 4] = ["NAME", "STATE", "AGENT", "HARP"];

/// How many characters of a first prompt stand as a row's label.
const LABEL_CHARS: usize = 40;

/// What a session is called on its row (owner 2026-11-30): its title, else
/// the first prompt of its transcript, else its harp. One line, cut at
/// [`LABEL_CHARS`].
pub fn label_of(session: &v1::Session) -> String {
    let one_line = |text: &str| {
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        match words.chars().count() > LABEL_CHARS {
            true => format!(
                "{}\u{2026}",
                words.chars().take(LABEL_CHARS).collect::<String>()
            ),
            false => words,
        }
    };
    [&session.title, &session.summary]
        .into_iter()
        .map(|text| one_line(text))
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| last(&session.name).to_string())
}

/// A key, as the screen takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Down,
    Up,
    Tab,
    Enter,
    Backspace,
    Esc,
    PageUp,
    PageDown,
    Home,
    End,
    /// The mouse wheel, one notch.
    WheelUp,
    WheelDown,
    Digit(u8),
    Char(char),
    /// A whole line typed at a prompt (the text seam's).
    Text(String),
}

impl Key {
    /// The key a seam's line names: `down`, `up`, `tab`, `enter`, `esc`, a
    /// digit or one letter; none for anything else.
    pub fn named(word: &str) -> Option<Key> {
        let mut chars = word.chars();
        match (word, chars.next(), chars.next()) {
            ("down", ..) => Some(Key::Down),
            ("up", ..) => Some(Key::Up),
            ("tab", ..) => Some(Key::Tab),
            ("enter", ..) => Some(Key::Enter),
            ("esc", ..) => Some(Key::Esc),
            ("pgup", ..) => Some(Key::PageUp),
            ("pgdn", ..) => Some(Key::PageDown),
            ("home", ..) => Some(Key::Home),
            ("end", ..) => Some(Key::End),
            (_, Some(c), None) => Some(match c.to_digit(10) {
                Some(n @ 1..=9) => Key::Digit(n as u8),
                _ => Key::Char(c),
            }),
            _ => None,
        }
    }
}

/// What a key asks the driver to do.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Choose `option` of `ask`: answered at once, an `allow-always`'s rule
    /// written with it.
    Choose {
        ask: Box<v1::Approval>,
        option: String,
    },
    /// `text` to `session` (its full name) at `delivery` (`wake`, `steer`,
    /// `urgent` or `interrupt`), as `session send` sends it.
    Send {
        session: String,
        delivery: String,
        text: String,
    },
    /// `session title`: `session` (its full name) given `title`.
    Title {
        session: String,
        title: String,
    },
    /// `agent edit --description`: `agent` of `project` (its short name)
    /// given `description`.
    AgentDescription {
        project: String,
        agent: String,
        description: String,
    },
    /// `session title`: the titler writes `session`'s title again.
    Retitle {
        session: String,
    },
    /// `session close`: `session` (its full name) closed, confirmed.
    Close {
        session: String,
    },
    /// `session stop`: the run `session` is on stopped, confirmed.
    Stop {
        session: String,
    },
    /// The ended sessions were turned on or off: the watch is opened again,
    /// asking for what is now wanted.
    Reopen,
    Quit,
}

/// What the prompt line is asking for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asking {
    /// The filter, `field=value`.
    Filter,
    /// The text of a message to `session`.
    Message { session: String },
    /// The title of `session`.
    Title { session: String },
    /// The description of `agent` of `project`.
    AgentDescription { project: String, agent: String },
    /// The delivery of a message of `text` to `session`.
    Delivery { session: String, text: String },
}

/// A close or a stop waiting for its yes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Confirm {
    Close(String),
    Stop(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Table,
    Asks,
    Log,
}

/// The screen's state.
pub struct Screen {
    /// Whether the watch asks for the ended sessions too.
    ended: bool,
    /// The person's home directory, which a project line's root shows as `~`.
    home: String,
    scope: String,
    /// The watch's rows, by name.
    sessions: BTreeMap<String, v1::Session>,
    /// The asks waiting, by name; the settled ones the person was told of.
    asks: BTreeMap<String, v1::Approval>,
    settled: BTreeMap<String, v1::Approval>,
    /// Every ask the person has been shown or told of: a bell is for an ask
    /// not in it, once.
    seen_asks: BTreeSet<String>,
    /// The icon of the ask state, the display's to choose.
    icon: &'static str,
    /// The glyph that leads a fault's log line, the display's to choose.
    fault_icon: &'static str,
    /// A new ask arrived since the bell was last taken.
    bell: bool,
    /// The log of the session the watch carries one for, oldest first.
    logs: BTreeMap<String, Vec<v1::TopLog>>,
    /// Where a log was scrolled back to, by session: how many of its entries
    /// are in view, and how many it had when it was left. A log with none
    /// follows its newest entries.
    log_end: BTreeMap<String, (usize, usize)>,
    waiting: bool,
    /// Whether the watch has said anything, or been found absent: until
    /// then there is nothing true to draw.
    heard: bool,
    selected: Option<String>,
    /// The selected session that left the view and is kept, ended, until
    /// the selection moves.
    lingering: Option<String>,
    focus: Focus,
    ask_cursor: usize,
    /// Typed filters: field to value.
    filters: BTreeMap<String, String>,
    /// None: owners with their children, indented.
    sort: Option<Sort>,
    prompt: Option<String>,
    /// Whether the selected session's details are open.
    details: bool,
    /// What each project's agents say they are for, by project then agent,
    /// as the loop read them from the daemon.
    agents: BTreeMap<String, BTreeMap<String, String>>,
    /// What `prompt` is for.
    asking: Asking,
    /// A close or a stop asked, until it is answered.
    confirm: Option<Confirm>,
    notice: Option<String>,
    /// The screen's clock, whole seconds since the epoch, as the loop last
    /// told it ([`Screen::tick`]); none until told, and no timer before.
    /// The model never reads the system clock.
    now: Option<i64>,
    /// The terminal's size as last told: none until a display says it.
    size: Option<(u16, u16)>,
}

/// What a span of a line is, as a fact: the display decides how that looks
/// (a colour where the terminal has one, else a weight), the seam says none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// A session whose run is live.
    Live,
    /// A session that has ended.
    Ended,
    /// An ask waits on it.
    Ask,
    /// Said for the record: an age, a clock time, a lifecycle line, a settled ask.
    Quiet,
    /// A line the person's eye is to land on: a close or stop confirmation.
    Strong,
    /// The user's own words in a log: a prompt.
    User,
    /// The assistant's words in a log.
    Assistant,
    /// A tool call.
    Tool,
    /// A failure.
    Fault,
    /// The mark and the numbers the keys answer by.
    Cursor,
}

/// A line that names the project of the rows after it, drawn before the row
/// at index `before` (an index into `Frame::rows`, which holds real rows
/// only: `selected` and `alerts` never name a group line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub before: usize,
    pub text: String,
}

/// A span of a line, in characters from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: usize,
    pub len: usize,
    pub tone: Tone,
}

/// A screen's drawing: its lines in sections.
#[derive(Debug, Default, PartialEq)]
pub struct Frame {
    pub header: String,
    /// The status line and a pending close or stop confirmation, when there are any.
    pub status: Vec<String>,
    pub columns: String,
    pub rows: Vec<String>,
    /// The row marked, an index into `rows`.
    pub selected: Option<usize>,
    pub asks_title: String,
    pub asks: Vec<String>,
    pub log_title: String,
    pub log: Vec<String>,
    /// The rows (indexes into `rows`) an ask waits on: painted highlighted.
    pub alerts: Vec<usize>,
    /// Whether this frame is drawn for a new ask: the terminal rings.
    pub bell: bool,
    /// The tones of each line of `status`, `rows`, `asks` and `log`, one
    /// list a line, spans in characters of the line as the frame says it.
    /// Facts for the display; the seam's text holds none.
    pub status_marks: Vec<Vec<Mark>>,
    pub row_marks: Vec<Vec<Mark>>,
    pub ask_marks: Vec<Vec<Mark>>,
    pub log_marks: Vec<Vec<Mark>>,
    /// Whether the asks, not the table, have the focus: the display's key
    /// help follows it.
    pub asks_focused: bool,
    /// Whether the selected session has an ask waiting. With none, the
    /// display draws no asks pane, the focus skips it and no answer key is
    /// hinted.
    pub asks_waiting: bool,
    /// The header's words for the asks waiting in the whole deck, none when
    /// none wait: the same words are inside `header`, where the text seam
    /// reads them, and the display tones them.
    pub asks_banner: Option<String>,
    /// Whether the log has the focus (the help line names its keys).
    pub log_focused: bool,
    /// The tones of each line of `details`.
    pub details_marks: Vec<Vec<Mark>>,
    /// The harp of each row, in the rows' order (a row's first words are its
    /// label, which is not it).
    pub harps: Vec<String>,
    /// Whether the selected session's details take the reading pane's place.
    pub details_open: bool,
    pub details_title: String,
    pub details: Vec<String>,
    /// The project lines among the rows, where the rows of several projects
    /// are in view and in tree order.
    pub groups: Vec<Group>,
    /// Set when the terminal is smaller than the screen can be drawn in:
    /// the one line to show instead of the rest (DRAFT wording).
    pub small: Option<String>,
}

/// The fewest columns the screen is drawn in.
pub const MIN_WIDTH: u16 = 40;
/// The fewest rows the screen is drawn in.
pub const MIN_HEIGHT: u16 = 10;

/// What to say instead of the screen on a terminal of `width` x `height`,
/// when it is smaller than [`MIN_WIDTH`] x [`MIN_HEIGHT`]. DRAFT wording,
/// the owner's to review.
pub fn too_small(width: u16, height: u16) -> Option<String> {
    (width < MIN_WIDTH || height < MIN_HEIGHT)
        .then(|| format!("terminal too small (needs {MIN_WIDTH}x{MIN_HEIGHT})"))
}

impl Frame {
    /// The frame as the seam writes it: plain lines, ended by a line `---`.
    pub fn text(&self) -> String {
        if let Some(said) = &self.small {
            return format!("{said}\n---\n");
        }
        let mut lines = vec![self.header.clone()];
        lines.extend(self.status.iter().cloned());
        if !self.alerts.is_empty() {
            let names: Vec<&str> = self
                .alerts
                .iter()
                .filter_map(|&at| match self.harps.get(at) {
                    Some(harp) => Some(harp.as_str()),
                    None => self.rows.get(at)?.split_whitespace().next(),
                })
                .collect();
            lines.push(format!("highlighted: {}", names.join(", ")));
        }
        if self.bell {
            lines.push("bell".to_string());
        }
        lines.push(format!("  {}", self.columns));
        for (at, row) in self.rows.iter().enumerate() {
            lines.extend(
                self.groups
                    .iter()
                    .filter(|group| group.before == at)
                    .map(|group| group.text.clone()),
            );
            let mark = if self.selected == Some(at) {
                "> "
            } else {
                "  "
            };
            lines.push(format!("{mark}{row}"));
        }
        if self.details_open {
            lines.push(self.details_title.clone());
            lines.extend(self.details.iter().cloned());
        } else {
            lines.push(self.asks_title.clone());
            lines.extend(self.asks.iter().cloned());
            lines.push(self.log_title.clone());
            lines.extend(self.log.iter().cloned());
        }
        lines.push("---".to_string());
        lines.join("\n") + "\n"
    }
}

/// How many terminal columns `text` takes: a wide character (the ask
/// icon) is two, as the display counts them.
fn columns_of(text: &str) -> usize {
    ratatui::text::Span::raw(text).width()
}

fn last(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or_default()
}

/// The project a session's name is under (`projects/{project}/sessions/..`).
fn project_of(name: &str) -> &str {
    name.split('/').nth(1).unwrap_or_default()
}

fn state_word(session: &v1::Session) -> String {
    v1::session::State::try_from(session.state)
        .map(|state| format!("{state:?}").to_lowercase())
        .unwrap_or_default()
}

/// The state a row says: a live session's activity (`working` while a turn
/// is in flight, `waiting` while it waits on a tool, else `idle`) where the daemon gave it, else the session's
/// own state word (`ended`, or `live` with no activity said).
fn state_shown(session: &v1::Session) -> String {
    use v1::session::{Activity, State};
    let live = session.state == State::Live as i32;
    match Activity::try_from(session.activity) {
        Ok(Activity::Working) if live => "working".to_string(),
        Ok(Activity::WaitingOnTool) if live => "waiting".to_string(),
        Ok(Activity::Idle) if live => "idle".to_string(),
        _ => state_word(session),
    }
}

/// What a row says of its session's outbox, after its state and age (a DRAFT
/// wording for the owner): the records waiting (`queued 3`) or being
/// delivered (`draining 3`). A clear outbox is the usual state of a session,
/// and a session that never held a record has none: both say nothing.
fn outbox_shown(session: &v1::Session) -> Option<String> {
    use v1::session_outbox::Phase;
    let outbox = session.outbox.as_ref()?;
    let word = match Phase::try_from(outbox.phase) {
        Ok(Phase::Queued) => "queued",
        Ok(Phase::Draining) => "draining",
        _ => return None,
    };
    Some(format!("{word} {}", outbox.entries))
}

impl Screen {
    /// A screen of `scope` (a words for the header), sorted by `sort`, none
    /// meaning the owner tree.
    pub fn new(scope: &str, sort: Option<Sort>) -> Screen {
        Screen {
            ended: false,
            home: String::new(),
            scope: scope.to_string(),
            sessions: BTreeMap::new(),
            asks: BTreeMap::new(),
            settled: BTreeMap::new(),
            seen_asks: BTreeSet::new(),
            icon: ICON_ASCII,
            fault_icon: FAULT_ASCII,
            bell: false,
            logs: BTreeMap::new(),
            log_end: BTreeMap::new(),
            waiting: false,
            heard: false,
            selected: None,
            lingering: None,
            focus: Focus::Table,
            ask_cursor: 0,
            filters: BTreeMap::new(),
            sort,
            prompt: None,
            details: false,
            agents: BTreeMap::new(),
            asking: Asking::Filter,
            confirm: None,
            notice: None,
            now: None,
            size: None,
        }
    }

    /// The time now, whole seconds since the epoch: what each row's timer
    /// counts up to. The loop tells it on every pass; a test drives it.
    pub fn tick(&mut self, now: i64) {
        self.now = Some(now);
    }

    /// The terminal is now `width` x `height`. Nothing else of the screen
    /// changes: its prompt, selection and filters wait for a size it fits.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = Some((width, height));
    }

    /// The screen whose project lines show `home` as `~`.
    pub fn with_home(mut self, home: &str) -> Screen {
        self.home = home.to_string();
        self
    }

    /// The screen with `icon` before `ASK`: the display says which its
    /// terminal can draw; the seam keeps [`ICON_ASCII`].
    pub fn with_icon(mut self, icon: &'static str) -> Screen {
        self.icon = icon;
        self
    }

    /// The screen with `fault_icon` leading each fault's log line; the seam
    /// keeps [`FAULT_ASCII`].
    pub fn with_fault_icon(mut self, fault_icon: &'static str) -> Screen {
        self.fault_icon = fault_icon;
        self
    }

    /// No daemon serves (again).
    pub fn wait(&mut self) {
        self.waiting = true;
        self.heard = true;
    }

    /// Whether the screen has something to draw.
    pub fn ready(&self) -> bool {
        self.heard
    }

    /// Whether a new ask arrived since the last call; taken once.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }

    /// Say `text` on the status line.
    pub fn say(&mut self, text: &str) {
        self.notice = Some(text.to_string());
    }

    /// Take in what the watch said.
    pub fn apply(&mut self, event: v1::TopEvent) {
        use v1::top_event::Event;
        let Some(event) = event.event else { return };
        match event {
            Event::Waiting(_) => self.wait(),
            Event::Snapshot(snapshot) => {
                self.waiting = false;
                // The person opening the deck is told of the asks already
                // waiting, once; a later snapshot (a daemon that came back)
                // holds asks they were shown.
                let opening = !self.heard;
                self.heard = true;
                self.sessions = snapshot
                    .sessions
                    .into_iter()
                    .map(|session| (session.name.clone(), session))
                    .collect();
                self.asks = snapshot
                    .approvals
                    .into_iter()
                    .map(|ask| (ask_key(&ask), ask))
                    .collect();
                self.bell |= opening && !self.asks.is_empty();
                self.seen_asks.extend(self.asks.keys().cloned());
                self.logs.clear();
                self.log_end.clear();
                self.lingering = None;
            }
            Event::SessionChanged(changed) => {
                if let Some(session) = changed.session {
                    if self.lingering.as_ref() == Some(&session.name) {
                        self.lingering = None;
                    }
                    self.sessions.insert(session.name.clone(), session);
                }
            }
            Event::SessionRemoved(removed) => self.removed(&removed),
            Event::ApprovalAsked(asked) => {
                if let Some(ask) = asked.approval {
                    let waiting = ask.state == "waiting" || ask.state.is_empty();
                    if self.seen_asks.insert(ask_key(&ask)) && waiting {
                        self.bell = true;
                    }
                    self.asks.insert(ask_key(&ask), ask);
                }
            }
            Event::ApprovalSettled(settled) => {
                if let Some(ask) = settled.approval {
                    self.asks.remove(&ask_key(&ask));
                    self.settled.insert(ask_key(&ask), ask);
                }
            }
            Event::Log(log) => self.logs.entry(log.session.clone()).or_default().push(log),
        }
    }

    /// A session the watch took out of the view. The one the selection is on
    /// that only left the filter (its run ended) stays, marked ended, until
    /// the selection moves, so its last words can be read where it was; every
    /// other, and one destroyed, goes.
    fn removed(&mut self, removed: &v1::TopSessionRemoved) {
        let left_filter = removed.reason == v1::top_session_removed::Reason::LeftFilter as i32;
        let selected = self.selected_name().as_deref() == Some(removed.name.as_str());
        match self.sessions.get_mut(&removed.name) {
            Some(session) if left_filter && selected => {
                session.state = v1::session::State::Ended as i32;
                self.lingering = Some(removed.name.clone());
            }
            _ => {
                self.sessions.remove(&removed.name);
                if self.lingering.as_ref() == Some(&removed.name) {
                    self.lingering = None;
                }
            }
        }
    }

    fn visible(&self, session: &v1::Session) -> bool {
        self.filters.iter().all(|(field, value)| {
            let has = |values: &[String]| values.iter().any(|v| v == value);
            match field.as_str() {
                "agent" => session.agent == *value,
                "engine" => session.engine == *value,
                "profile" => has(&session.profiles),
                "tag" => has(&session.tags),
                "owner" => last(&session.owner) == value,
                "name" => {
                    let wanted = value.to_lowercase();
                    [&session.title, &session.summary, &session.name]
                        .iter()
                        .any(|text| text.to_lowercase().contains(&wanted))
                }
                "state" => state_shown(session) == *value || state_word(session) == *value,
                _ => true,
            }
        })
    }

    /// The rows in view, in order, each with its depth.
    fn rows(&self) -> Vec<(usize, &v1::Session)> {
        let mut in_view: Vec<&v1::Session> = self
            .sessions
            .values()
            .filter(|session| self.visible(session))
            .collect();
        if let Some(sort) = &self.sort {
            let mut owned: Vec<v1::Session> = in_view.iter().map(|s| (*s).clone()).collect();
            sort.order(&mut owned);
            let names: Vec<String> = owned.into_iter().map(|s| s.name).collect();
            return names
                .iter()
                .filter_map(|name| self.sessions.get(name))
                .map(|session| (0, session))
                .collect();
        }
        in_view.sort_by_key(|session| {
            std::cmp::Reverse(session.start_time.as_ref().map_or(0, |at| at.seconds))
        });
        let names: Vec<&str> = in_view.iter().map(|s| s.name.as_str()).collect();
        let mut rows = Vec::new();
        let mut roots: Vec<&&v1::Session> = in_view
            .iter()
            .filter(|s| s.owner.is_empty() || !names.contains(&s.owner.as_str()))
            .collect();
        // A project's roots together, the projects in the order of their
        // newest root: one project's order is unchanged.
        let mut projects: Vec<&str> = Vec::new();
        for root in &roots {
            if !projects.contains(&project_of(&root.name)) {
                projects.push(project_of(&root.name));
            }
        }
        roots.sort_by_key(|root| projects.iter().position(|p| *p == project_of(&root.name)));
        let mut seen: std::collections::HashSet<*const v1::Session> =
            std::collections::HashSet::new();
        for root in roots {
            Self::descend(&in_view, root, 0, &mut rows, &mut seen);
        }
        // A session no root reaches sits in an ownership cycle (itself, or
        // each other): shown as a root rather than dropped from the screen.
        for orphan in &in_view {
            if !seen.contains(&std::ptr::from_ref(*orphan)) {
                Self::descend(&in_view, orphan, 0, &mut rows, &mut seen);
            }
        }
        rows
    }

    fn descend<'s>(
        all: &[&'s v1::Session],
        at: &'s v1::Session,
        depth: usize,
        rows: &mut Vec<(usize, &'s v1::Session)>,
        seen: &mut std::collections::HashSet<*const v1::Session>,
    ) {
        if !seen.insert(std::ptr::from_ref(at)) {
            return;
        }
        rows.push((depth, at));
        // An empty owner means no parent: it never matches a name.
        let mut kids: Vec<&&v1::Session> = all
            .iter()
            .filter(|s| !s.owner.is_empty() && s.owner == at.name)
            .collect();
        kids.sort_by_key(|s| s.start_time.as_ref().map_or(0, |t| t.seconds));
        for kid in kids {
            Self::descend(all, kid, depth + 1, rows, seen);
        }
    }

    /// The name of the session the selection is on: the one chosen if it
    /// is in view, else the first row.
    pub fn selected_name(&self) -> Option<String> {
        let rows = self.rows();
        rows.iter()
            .find(|(_, s)| Some(&s.name) == self.selected.as_ref())
            .or(rows.first())
            .map(|(_, s)| s.name.clone())
    }

    fn waiting_asks(&self, session: &str) -> Vec<&v1::Approval> {
        self.asks
            .values()
            .filter(|ask| ask.child == session)
            .collect()
    }

    /// The asks section's asks for `session`: every waiting one, then the
    /// last few settled, newest first. Settled asks stay only to say what
    /// became of an answer, so a few are enough: more would bury the waiting
    /// ones under asks nobody needs to read again.
    fn shown_asks(&self, session: &str) -> Vec<&v1::Approval> {
        let mut asks = self.waiting_asks(session);
        let mut settled: Vec<&v1::Approval> = self
            .settled
            .values()
            .filter(|ask| ask.child == session && !self.asks.contains_key(&ask_key(ask)))
            .collect();
        settled.sort_by(|a, b| {
            let when = |ask: &v1::Approval| ask.ask_time.as_ref().map_or(0, |t| t.seconds);
            when(b).cmp(&when(a)).then_with(|| a.name.cmp(&b.name))
        });
        asks.extend(settled.into_iter().take(SETTLED_SHOWN));
        asks
    }

    /// The asks waiting on every session but `session`: those of rows the
    /// filters hide among them, so none is ever out of the person's reach.
    fn other_asks(&self, session: Option<&str>) -> Vec<&v1::Approval> {
        self.asks
            .values()
            .filter(|ask| Some(ask.child.as_str()) != session)
            .collect()
    }

    /// The asks the digit keys can answer: the selected session's, then
    /// every other waiting ask of the deck.
    fn answerable(&self, session: Option<&str>) -> Vec<&v1::Approval> {
        let mut asks = session.map_or_else(Vec::new, |name| self.waiting_asks(name));
        asks.extend(self.other_asks(session));
        asks
    }

    /// Whether any ask waits, on a row in view or not.
    fn has_waiting_asks(&self) -> bool {
        !self.asks.is_empty()
    }

    /// The pane with the focus: the asks only while one waits, the table
    /// when the asks it had were answered or went.
    fn focus(&self) -> Focus {
        match self.focus == Focus::Asks && !self.has_waiting_asks() {
            true => Focus::Table,
            false => self.focus,
        }
    }

    /// The ask the digit keys answer: the cursor's among the waiting ones.
    fn ask_in_focus(&self, session: Option<&str>) -> Option<&v1::Approval> {
        let waiting = self.answerable(session);
        waiting
            .get(self.ask_cursor.min(waiting.len().saturating_sub(1)))
            .copied()
    }

    /// Whether the watch is to ask for the ended sessions.
    pub fn shows_ended(&self) -> bool {
        self.ended
    }

    /// The watch starts out asking for the ended sessions, or not.
    pub fn with_ended(mut self, ended: bool) -> Screen {
        self.ended = ended;
        self
    }

    /// Whether the filter prompt is open.
    pub fn prompting(&self) -> bool {
        self.prompt.is_some()
    }

    /// Take a key.
    pub fn key(&mut self, key: Key) -> Option<Effect> {
        self.notice = None;
        if let Some(typed) = self.prompt.take() {
            return self.typing(typed, key);
        }
        if let Some(confirm) = self.confirm.take() {
            return self.confirmed(key, confirm);
        }
        let before = self.selected_name();
        self.focus = self.focus();
        match key {
            Key::Char('q') => Some(Effect::Quit),
            Key::Tab => {
                self.focus = match (self.focus, self.has_waiting_asks()) {
                    (Focus::Table, true) => Focus::Asks,
                    (Focus::Table, false) | (Focus::Asks, _) => Focus::Log,
                    (Focus::Log, _) => Focus::Table,
                };
                None
            }
            Key::PageUp | Key::PageDown | Key::Home | Key::End if self.focus == Focus::Log => {
                self.scroll(before.as_deref(), key);
                None
            }
            Key::Up | Key::Down if self.focus == Focus::Log => {
                self.scroll(before.as_deref(), key);
                None
            }
            Key::WheelUp | Key::WheelDown => {
                self.scroll(before.as_deref(), key);
                None
            }
            Key::Down | Key::Up if self.focus == Focus::Asks => {
                let count = self.answerable(before.as_deref()).len();
                self.ask_cursor = match key {
                    Key::Down => (self.ask_cursor + 1).min(count.saturating_sub(1)),
                    _ => self.ask_cursor.saturating_sub(1),
                };
                None
            }
            Key::Down | Key::Up => {
                self.move_selection(key == Key::Down);
                None
            }
            Key::Digit(n) => self.chosen(before.as_deref(), usize::from(n)),
            Key::Char('s') => {
                self.sort = Some(match &self.sort {
                    Some(sort) => sort.next(),
                    None => Sort::first(),
                });
                None
            }
            Key::Char('r') => {
                self.sort = Some(match &self.sort {
                    Some(sort) => sort.reversed(),
                    None => Sort::first().reversed(),
                });
                None
            }
            Key::Char('e') => {
                self.ended = !self.ended;
                self.notice = Some(
                    match self.ended {
                        true => "ended sessions shown",
                        false => "ended sessions hidden",
                    }
                    .to_string(),
                );
                Some(Effect::Reopen)
            }
            Key::Char('f') => {
                self.asking = Asking::Filter;
                self.prompt = Some(String::new());
                None
            }
            Key::Enter | Key::Esc | Key::Char('d' | 'm' | 'c' | 'x' | 't' | 'g' | 'a') => {
                self.session_key(&key, before)
            }
            _ => None,
        }
    }

    /// The keys that act on the selected session `before`: its details
    /// (Enter, `d`, closed by Esc), its agent's description (`a`, with the
    /// details open, typed on the prompt line), a message (`m`), a title (`t`, typed on
    /// the prompt line; Esc cancels), the titler's again (`g`), a close
    /// (`c`) and a stop (`x`), the last two asking first.
    fn session_key(&mut self, key: &Key, before: Option<String>) -> Option<Effect> {
        match key {
            Key::Enter | Key::Char('d') if before.is_some() => self.details = true,
            Key::Esc => self.details = false,
            Key::Char('m') => {
                if let Some(session) = before {
                    self.asking = Asking::Message { session };
                    self.prompt = Some(String::new());
                }
            }
            Key::Char('t') => {
                if let Some(session) = before {
                    self.asking = Asking::Title { session };
                    self.prompt = Some(String::new());
                }
            }
            Key::Char('a') => {
                if let Some((project, agent)) = self.details_agent() {
                    self.asking = Asking::AgentDescription { project, agent };
                    self.prompt = Some(String::new());
                }
            }
            Key::Char('g') => return before.map(|session| Effect::Retitle { session }),
            Key::Char('c') => self.confirm = before.map(Confirm::Close),
            Key::Char('x') => self.confirm = before.map(Confirm::Stop),
            _ => {}
        }
        None
    }

    /// The project and agent of the selected session whose details are open;
    /// none when they are closed or the session has no agent.
    fn details_agent(&self) -> Option<(String, String)> {
        let session = self.sessions.get(&self.selected_name()?)?;
        (self.details && !session.agent.is_empty())
            .then(|| (project_of(&session.name).to_string(), session.agent.clone()))
    }

    /// The project whose agents the details need and the screen has not
    /// heard: the loop reads them ([`Screen::agents_heard`]).
    pub fn agents_wanted(&self) -> Option<String> {
        let (project, _) = self.details_agent()?;
        (!self.agents.contains_key(&project)).then_some(project)
    }

    /// What `project`'s agents say they are for, each by its id.
    pub fn agents_heard(&mut self, project: &str, agents: Vec<(String, String)>) {
        self.agents
            .insert(project.to_string(), agents.into_iter().collect());
    }

    /// `project`'s agents are to be read again (one was written).
    pub fn agents_forget(&mut self, project: &str) {
        self.agents.remove(project);
    }

    /// A key while a close or a stop waits for its yes: only `y` goes
    /// ahead, the default is no, and any other key leaves it asked.
    fn confirmed(&mut self, key: Key, confirm: Confirm) -> Option<Effect> {
        match (key, confirm) {
            (Key::Char('y'), Confirm::Close(session)) => Some(Effect::Close { session }),
            (Key::Char('y'), Confirm::Stop(session)) => Some(Effect::Stop { session }),
            (Key::Char('n') | Key::Esc | Key::Enter, Confirm::Close(_)) => {
                self.notice = Some("not closed".to_string());
                None
            }
            (Key::Char('n') | Key::Esc | Key::Enter, Confirm::Stop(_)) => {
                self.notice = Some("not stopped".to_string());
                None
            }
            (_, confirm) => {
                self.confirm = Some(confirm);
                None
            }
        }
    }

    /// How many log entries a page, and a notch of the wheel, move.
    fn log_page(&self) -> usize {
        self.size
            .map_or(LOG_PAGE, |(_, height)| usize::from(height) / 3)
            .max(3)
    }

    /// Move the view of `session`'s log: back toward its oldest entries or
    /// forward to its newest, which it then follows.
    fn scroll(&mut self, session: Option<&str>, key: Key) {
        let Some(session) = session else { return };
        let total = self.logs.get(session).map_or(0, Vec::len);
        let page = self.log_page();
        let (end, held) = self.log_end.get(session).copied().unwrap_or((total, total));
        let end = end.min(total);
        let to = match key {
            Key::PageUp => end.saturating_sub(page),
            Key::Up => end.saturating_sub(1),
            Key::WheelUp => end.saturating_sub(3),
            Key::Home => page,
            Key::PageDown => end + page,
            Key::Down => end + 1,
            Key::WheelDown => end + 3,
            _ => total,
        }
        .max(page.min(total))
        .min(total);
        match to >= total {
            true => self.log_end.remove(session),
            false => self
                .log_end
                .insert(session.to_string(), (to, held.min(total))),
        };
    }

    fn chosen(&mut self, session: Option<&str>, nth: usize) -> Option<Effect> {
        let Some(ask) = self.ask_in_focus(session).cloned() else {
            // Nothing waits: if an ask was settled meanwhile (elsewhere), say
            // how, rather than leaving the key unanswered.
            if let Some(settled) = session.and_then(|name| self.shown_asks(name).first().copied()) {
                let how = match settled.option.is_empty() {
                    true => settled.state.clone(),
                    false => format!("{} ({})", settled.state, settled.option),
                };
                self.notice = Some(format!(
                    "{} was already settled, {how}",
                    last(&settled.name)
                ));
            }
            return None;
        };
        let option = ask.options.get(nth - 1)?.id.clone();
        Some(Effect::Choose {
            ask: Box::new(ask),
            option,
        })
    }

    fn move_selection(&mut self, down: bool) {
        let rows = self.rows();
        let at = rows
            .iter()
            .position(|(_, s)| Some(&s.name) == self.selected_name().as_ref())
            .unwrap_or(0);
        let to = match down {
            true => (at + 1).min(rows.len().saturating_sub(1)),
            false => at.saturating_sub(1),
        };
        self.selected = rows.get(to).map(|(_, s)| s.name.clone());
        self.ask_cursor = 0;
        if let Some(gone) = self.lingering.take() {
            if self.selected.as_ref() != Some(&gone) {
                self.sessions.remove(&gone);
            } else {
                self.lingering = Some(gone);
            }
        }
    }

    /// A key while the filter prompt is open.
    fn typing(&mut self, mut typed: String, key: Key) -> Option<Effect> {
        match key {
            Key::Char(c) => typed.push(c),
            Key::Backspace => {
                typed.pop();
            }
            Key::Text(line) => return self.submitted(&line),
            Key::Enter => return self.submitted(&typed),
            Key::Esc => return None,
            _ => {}
        }
        self.prompt = Some(typed);
        None
    }

    /// A line given to the prompt line, for what it asks.
    fn submitted(&mut self, line: &str) -> Option<Effect> {
        match std::mem::replace(&mut self.asking, Asking::Filter) {
            Asking::Filter => self.filter(line),
            Asking::Message { session } => {
                let text = line.trim();
                if !text.is_empty() {
                    self.asking = Asking::Delivery {
                        session,
                        text: text.to_string(),
                    };
                    self.prompt = Some(String::new());
                }
                None
            }
            Asking::Title { session } => {
                let title = line.trim();
                // A blank line is no title: it writes nothing (Esc cancels).
                (!title.is_empty()).then(|| Effect::Title {
                    session,
                    title: title.to_string(),
                })
            }
            Asking::AgentDescription { project, agent } => {
                let description = line.trim();
                // A blank line writes nothing, as a title's does (Esc cancels).
                (!description.is_empty()).then(|| Effect::AgentDescription {
                    project,
                    agent,
                    description: description.to_string(),
                })
            }
            Asking::Delivery { session, text } => {
                let delivery = match line.trim() {
                    "" => "wake",
                    word @ ("wake" | "steer" | "urgent" | "interrupt") => word,
                    other => {
                        self.notice = Some(plain(&format!(
                            "{other} is no delivery: wake, steer, urgent or interrupt"
                        )));
                        return None;
                    }
                };
                Some(Effect::Send {
                    session,
                    delivery: delivery.to_string(),
                    text,
                })
            }
        }
    }

    fn filter(&mut self, line: &str) -> Option<Effect> {
        match line.split_once('=') {
            Some((field, value)) if !value.is_empty() => {
                self.filters
                    .insert(field.trim().to_string(), value.trim().to_string());
            }
            _ => self.filters.clear(),
        }
        None
    }

    fn header(&self) -> String {
        let filter = match self.filters.is_empty() {
            true => "none".to_string(),
            false => self
                .filters
                .iter()
                .map(|(field, value)| format!("{field}={value}"))
                .collect::<Vec<_>>()
                .join(","),
        };
        let sort = self.sort.as_ref().map_or("tree".to_string(), Sort::word);
        let waiting = self
            .asks_banner()
            .map(|banner| format!("  {banner}"))
            .unwrap_or_default();
        format!(
            "ctxloom deck{waiting}  scope: {}  filter: {filter}  sort: {sort}",
            self.scope
        )
    }

    /// How many asks wait in the whole deck, on a row in view or not: the
    /// header says it whatever the filters and the scroll.
    fn asks_banner(&self) -> Option<String> {
        let waiting = self.asks.len();
        (waiting > 0).then(|| {
            let noun = if waiting == 1 { "ask" } else { "asks" };
            format!("{} {waiting} {noun} waiting", self.icon)
        })
    }

    fn cells(&self, depth: usize, session: &v1::Session) -> Vec<String> {
        let label = label_of(session);
        let harp = last(&session.name);
        vec![
            format!("{}{label}", "  ".repeat(depth)),
            self.state_cell(session),
            session.agent.clone(),
            // A label that is the harp says it once.
            match label == harp {
                true => String::new(),
                false => harp.to_string(),
            },
        ]
    }

    /// The asks waiting on a session, whatever state its row is in: a
    /// waiting ask is never left off its row.
    fn asking(&self, session: &v1::Session) -> usize {
        self.waiting_asks(&session.name).len()
    }

    /// A row's state: its own, or `ASK` (and the count when several wait)
    /// while an ask waits on it. Plain words and a glyph: the colour is the
    /// display's.
    fn state_cell(&self, session: &v1::Session) -> String {
        let (state, _, age) = self.state_parts(session);
        let cell = match age {
            Some(age) => format!("{state} {age}"),
            None => state,
        };
        match outbox_shown(session) {
            Some(outbox) => format!("{cell} {outbox}"),
            None => cell,
        }
    }

    /// A row's state cell in its parts: the state's words, its tone and the
    /// age after it.
    fn state_parts(&self, session: &v1::Session) -> (String, Option<Tone>, Option<String>) {
        let (state, tone) = match self.asking(session) {
            0 => {
                let shown = state_shown(session);
                // A turn in flight, working or waiting on a tool, is green, an idle session plain, an ended
                // one dim; a live one the daemon said no activity of, green.
                let tone = match (v1::session::State::try_from(session.state), shown.as_str()) {
                    (_, "idle") => None,
                    (Ok(v1::session::State::Live), _) => Some(Tone::Live),
                    (Ok(v1::session::State::Ended), _) => Some(Tone::Ended),
                    _ => None,
                };
                (shown, tone)
            }
            waiting => {
                let count = if waiting == 1 {
                    String::new()
                } else {
                    format!(" x{waiting}")
                };
                // A live row says only that it asks; any other row keeps its
                // own state word, which an ask it left waiting must not hide.
                let own = match v1::session::State::try_from(session.state) {
                    Ok(v1::session::State::Live) => String::new(),
                    _ => format!("{} ", state_shown(session)),
                };
                (format!("{own}{} ASK{count}", self.icon), Some(Tone::Ask))
            }
        };
        let age = self.since(session).map(duration_text::format_age);
        (state, tone, age)
    }

    /// The tones of a row's state cell, which starts `start` characters in.
    fn state_marks(&self, session: &v1::Session, start: usize) -> Vec<Mark> {
        let (state, tone, age) = self.state_parts(session);
        let len = state.chars().count();
        let mut marks: Vec<Mark> = tone
            .map(|tone| Mark {
                at: start,
                len,
                tone,
            })
            .into_iter()
            .collect();
        if let Some(age) = age {
            marks.push(Mark {
                at: start + len + 1,
                len: age.chars().count(),
                tone: Tone::Quiet,
            });
        }
        marks
    }

    /// The time since the session's last status change, by the screen's
    /// clock; none before the clock is told or when the daemon gave no
    /// change time. A change time after the clock reads zero.
    fn since(&self, session: &v1::Session) -> Option<std::time::Duration> {
        let (now, changed) = (self.now?, session.state_change_time?);
        Some(std::time::Duration::from_secs(
            u64::try_from(now.saturating_sub(changed.seconds)).unwrap_or(0),
        ))
    }

    /// A row's marks: the state cell's, and the harp column quiet.
    fn row_marks_of(&self, session: &v1::Session, state_at: usize, harp_at: usize) -> Vec<Mark> {
        let mut marks = self.state_marks(session, state_at);
        let harp = last(&session.name);
        if label_of(session) != harp {
            marks.push(Mark {
                at: harp_at,
                len: harp.chars().count(),
                tone: Tone::Quiet,
            });
        }
        marks
    }

    /// The selected session as the daemon gives it, a line for each of what
    /// it says: the title first. Long values are the display's to wrap.
    fn details_section(&self, selected: Option<&str>) -> (String, Vec<String>, Vec<Vec<Mark>>) {
        let Some(session) = selected.and_then(|name| self.sessions.get(name)) else {
            return (String::new(), Vec::new(), Vec::new());
        };
        let title = format!("--- details of {}", last(&session.name));
        let at = |time: &Option<daemon_proto::google::protobuf::Timestamp>| {
            time.as_ref()
                .map(|t| sessions_application::stamp::text((*t).into()))
                .unwrap_or_default()
        };
        let list = |values: &[String]| {
            values
                .iter()
                .map(|v| last(v))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (state, age) = (
            state_shown(session),
            self.since(session).map(duration_text::format_age),
        );
        let mut fields: Vec<(&str, String)> = vec![
            ("title", session.title.clone()),
            ("first prompt", session.summary.clone()),
            ("name", session.name.clone()),
            (
                "state",
                match age {
                    Some(age) => format!("{state} for {age}"),
                    None => state,
                },
            ),
            ("agent", session.agent.clone()),
            (
                "agent description",
                self.agents
                    .get(project_of(&session.name))
                    .and_then(|agents| agents.get(&session.agent))
                    .cloned()
                    .unwrap_or_default(),
            ),
            ("engine", session.engine.clone()),
            ("profiles", session.profiles.join(", ")),
            ("tags", session.tags.join(", ")),
            ("owner", last(&session.owner).to_string()),
            ("children", list(&session.children)),
            ("started", at(&session.start_time)),
            ("ended", at(&session.end_time)),
            ("native session", session.native_session.clone()),
            ("project root", session.project_root.clone()),
            ("output folder", session.output_dir.clone()),
        ];
        if let Some(grant) = &session.grant {
            fields.push(("mcp servers", grant.mcp_servers.join(", ")));
            fields.push(("permissions", grant.permissions.clone()));
        }
        if let Some(failure) = &session.last_failure {
            fields.push((
                "last failure",
                format!("{} {}", failure.kind, failure.detail),
            ));
        }
        if !session.title_failure.is_empty() {
            fields.push(("title failure", session.title_failure.clone()));
        }
        let waiting: Vec<String> = self
            .waiting_asks(&session.name)
            .iter()
            .map(|ask| format!("{} {}", last(&ask.name), ask.tool_name))
            .collect();
        fields.push(("asks waiting", waiting.join("; ")));
        let width = fields.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
        let mut lines = Vec::new();
        let mut marks = Vec::new();
        for (key, value) in fields {
            let value = plain(&value);
            if value.is_empty() {
                continue;
            }
            lines.push(format!("  {key:<width$}  {value}"));
            marks.push(vec![Mark {
                at: 2,
                len: key.len(),
                tone: Tone::Quiet,
            }]);
        }
        (title, lines, marks)
    }

    /// The selected session's log as lines, the view it was scrolled to.
    fn log_section(&self, selected: Option<&str>) -> (Vec<String>, Vec<Vec<Mark>>) {
        selected
            .and_then(|name| self.logs.get(name).map(|entries| (name, entries)))
            .map(|(name, entries)| {
                let session = self.sessions.get(name);
                let of = Of {
                    project_root: session.map_or("", |s| s.project_root.as_str()),
                    engine: session.map_or("", |s| s.engine.as_str()),
                };
                let (end, held) = self
                    .log_end
                    .get(name)
                    .copied()
                    .unwrap_or((entries.len(), entries.len()));
                let mut lines = entries
                    .iter()
                    .take(end)
                    .flat_map(|entry| log_lines(entry, &of, self.fault_icon))
                    .collect::<Vec<_>>();
                // A log held back says how many entries came since.
                if entries.len() > held.max(end) {
                    let marker = format!("  \u{2193} {} new", entries.len() - held.max(end));
                    let len = marker.chars().count();
                    lines.push((
                        marker,
                        vec![Mark {
                            at: 0,
                            len,
                            tone: Tone::Strong,
                        }],
                    ));
                }
                lines
            })
            .unwrap_or_default()
            .into_iter()
            .unzip()
    }

    /// The frame of the screen as it stands.
    pub fn frame(&self) -> Frame {
        #[cfg(test)]
        FRAMES_BUILT.with(|built| built.set(built.get() + 1));
        let rows = self.rows();
        let table: Vec<Vec<String>> = rows
            .iter()
            .map(|(depth, session)| self.cells(*depth, session))
            .collect();
        let widths: Vec<usize> = (0..HEADER.len())
            .map(|c| {
                table
                    .iter()
                    .map(|row| columns_of(&row[c]))
                    .chain([HEADER[c].len()])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let line = |cells: &[String]| {
            cells
                .iter()
                .zip(&widths)
                .map(|(cell, width)| {
                    format!(
                        "{cell}{}",
                        " ".repeat(width.saturating_sub(columns_of(cell)))
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
                .trim_end()
                .to_string()
        };
        let selected_name = self.selected_name();
        let selected = rows
            .iter()
            .position(|(_, s)| Some(&s.name) == selected_name.as_ref());
        let alerts = rows
            .iter()
            .enumerate()
            .filter(|(_, (_, session))| self.asking(session) > 0)
            .map(|(at, _)| at)
            .collect();
        let harp = selected_name.as_deref().map(last).unwrap_or_default();
        let (status, status_marks): (Vec<String>, Vec<Vec<Mark>>) =
            self.status_lines().into_iter().unzip();
        let (asks, ask_marks): (Vec<String>, Vec<Vec<Mark>>) =
            self.ask_lines(selected_name.as_deref()).into_iter().unzip();
        let (log, log_marks) = self.log_section(selected_name.as_deref());
        let harp_at = widths[..3].iter().map(|w| w + 1).sum::<usize>();
        let row_marks = rows
            .iter()
            .map(|(_, session)| self.row_marks_of(session, widths[0] + 1, harp_at))
            .collect();
        let (details_title, details, details_marks) =
            self.details_section(selected_name.as_deref());
        Frame {
            header: self.header(),
            status,
            columns: line(&HEADER.map(String::from)),
            rows: table.iter().map(|cells| line(cells)).collect(),
            selected,
            asks_title: format!("--- asks of {harp}"),
            asks,
            log_title: format!("--- log of {harp}"),
            log,
            alerts,
            bell: false,
            status_marks,
            row_marks,
            ask_marks,
            log_marks,
            asks_focused: self.focus() == Focus::Asks,
            asks_waiting: self.has_waiting_asks(),
            asks_banner: self.asks_banner(),
            log_focused: self.focus() == Focus::Log,
            groups: self.groups(&rows),
            harps: rows
                .iter()
                .map(|(_, s)| last(&s.name).to_string())
                .collect(),
            details_open: self.details && selected_name.is_some(),
            details_title,
            details,
            details_marks,
            small: self
                .size
                .and_then(|(width, height)| too_small(width, height)),
        }
    }

    /// The status lines, each with its tones: the waiting notice, a pending
    /// close or stop confirmation, a filter being typed, the last notice.
    /// The project lines: one before the first row and before each row of a
    /// project other than the row above, when the rows are in tree order and
    /// are of more than one project. Sorted flat, rows are not grouped.
    fn groups(&self, rows: &[(usize, &v1::Session)]) -> Vec<Group> {
        let first = rows.first().map(|(_, s)| project_of(&s.name));
        let several = rows.iter().any(|(_, s)| Some(project_of(&s.name)) != first);
        if self.sort.is_some() || !several {
            return Vec::new();
        }
        let mut groups = Vec::new();
        let mut above = None;
        for (at, (_, session)) in rows.iter().enumerate() {
            let project = project_of(&session.name);
            if above != Some(project) {
                groups.push(Group {
                    before: at,
                    text: self.project_line(project, &session.project_root),
                });
                above = Some(project);
            }
        }
        groups
    }

    /// A project's line: its name and the end of its root's path, trimmed
    /// from the left to the columns left inside `  [` and `]`.
    fn project_line(&self, project: &str, root: &str) -> String {
        let room = self
            .size
            .map(|(width, _)| usize::from(width).saturating_sub(4));
        let label = ctxloom_presentation::project_label(project, root, &self.home, room);
        format!("  [{label}]")
    }

    fn status_lines(&self) -> Vec<(String, Vec<Mark>)> {
        let mut status: Vec<(String, Vec<Mark>)> = Vec::new();
        let said = |line: String| (line, Vec::new());
        if self.waiting {
            status.push(said(WAITING.to_string()));
        }
        if let Some(confirm) = &self.confirm {
            let (word, session) = match confirm {
                Confirm::Close(session) => ("close", session),
                Confirm::Stop(session) => ("stop", session),
            };
            let question = format!("{word} {}? [y/N]", last(session));
            let len = question.chars().count();
            status.push((
                plain(&question),
                vec![Mark {
                    at: 0,
                    len,
                    tone: Tone::Strong,
                }],
            ));
        }
        if let Some(typed) = &self.prompt {
            status.push(said(match &self.asking {
                Asking::Filter => format!("filter (field=value): {typed}"),
                Asking::Message { session } => {
                    format!("message to {}: {typed}", last(session))
                }
                Asking::Title { session } => format!("title of {}: {typed}", last(session)),
                Asking::AgentDescription { agent, .. } => {
                    format!("description of agent {agent}: {typed}")
                }
                Asking::Delivery { session, .. } => format!(
                    "delivery to {} (wake, steer, urgent or interrupt; wake if empty): {typed}",
                    last(session)
                ),
            }));
        }
        if let Some(notice) = &self.notice {
            // One status line each, whatever the words hold.
            status.extend(notice.lines().map(|line| said(plain(line))));
        }
        status
    }

    /// The asks pane's lines: the selected session's asks (waiting, then the
    /// last settled), then, under a line of their own, every other ask
    /// waiting in the deck, so none hides behind a filter or a row.
    fn ask_lines(&self, session: Option<&str>) -> Vec<(String, Vec<Mark>)> {
        let focus = self.ask_in_focus(session).map(ask_key);
        // The table's selected row alone carries a `>` while the asks do not
        // have the focus: another session's ask is marked only once they do.
        let others_focus = focus.as_deref().filter(|_| self.focus() == Focus::Asks);
        let mut lines = Vec::new();
        for ask in session.map_or_else(Vec::new, |name| self.shown_asks(name)) {
            lines.extend(ask_entry(ask, focus.as_deref(), None));
        }
        let others = self.other_asks(session);
        if !others.is_empty() {
            let heading = plain(&format!("  other asks waiting ({})", others.len()));
            let all = Mark {
                at: 0,
                len: heading.chars().count(),
                tone: Tone::Quiet,
            };
            lines.push((heading, vec![all]));
        }
        for ask in others {
            lines.extend(ask_entry(ask, others_focus, Some(last(&ask.child))));
        }
        lines
    }
}

/// One ask as the asks pane lists it: a waiting one with its options (and,
/// when it is the ask of a session not selected, the session it waits on), a
/// settled one as a quiet line saying how it was answered.
/// What a deck's asks are keyed by: the ask's id (its `uid`), which no other
/// ask shares, not its listed name, which widens and renumbers as asks settle.
fn ask_key(ask: &v1::Approval) -> String {
    match ask.uid.is_empty() {
        true => ask.name.clone(),
        false => ask.uid.clone(),
    }
}

fn ask_entry(
    ask: &v1::Approval,
    focus: Option<&str>,
    of: Option<&str>,
) -> Vec<(String, Vec<Mark>)> {
    let cursor = |at: usize, len: usize| Mark {
        at,
        len,
        tone: Tone::Cursor,
    };
    let name = last(&ask.name);
    let mut lines = Vec::new();
    if ask.state == "waiting" || ask.state.is_empty() {
        // `>` marks the ask the digit keys answer, as the table marks its
        // selected row.
        let focused = focus == Some(ask_key(ask).as_str());
        let mark = if focused { '>' } else { ' ' };
        // The ask the digit keys answer shows its whole input, over as many
        // lines as it has; the others stay one line.
        let (first, rest) = match focused {
            true => input_of(&ask.tool_name, &ask.input_excerpt),
            false => (ask.input_excerpt.clone(), Vec::new()),
        };
        let whose = of.map(|harp| format!("  ({harp})")).unwrap_or_default();
        lines.push((
            plain(format!("{mark} {name} {} {first}{whose}", ask.tool_name).trim_end()),
            if focused {
                vec![cursor(0, 1)]
            } else {
                Vec::new()
            },
        ));
        // The options are one line, each number its own mark.
        let mut options = "    ".to_string();
        let mut marks = Vec::new();
        for (at, option) in ask.options.iter().enumerate() {
            if at > 0 {
                options.push_str("   ");
            }
            let number = (at + 1).to_string();
            marks.push(cursor(options.chars().count(), number.len()));
            options.push_str(&format!("{number} {}", option.id));
        }
        if !ask.options.is_empty() {
            lines.push((plain(&options), marks));
        }
        lines.extend(rest.into_iter().map(|line| (plain(&line), Vec::new())));
    } else {
        // The state comes before the excerpt, which is the part a narrow
        // terminal cuts.
        let how = match ask.option.is_empty() {
            true => ask.state.clone(),
            false => format!("{} {}", ask.state, ask.option),
        };
        let line = plain(&format!(
            "  {name} {how} {} {}",
            ask.tool_name, ask.input_excerpt
        ));
        let all = Mark {
            at: 0,
            len: line.chars().count(),
            tone: Tone::Quiet,
        };
        lines.push((line, vec![all]));
    }
    lines
}

/// A waiting ask's input as the selected ask shows it: what goes on the
/// ask's own line, and the indented lines under its options. A command's own
/// line breaks are kept (a Bash call's input is its `command`), any other JSON
/// is pretty-printed under the tool's name, and text that is no JSON is shown
/// as it is. Past [`INPUT_LINES`] it ends with the count of lines left.
fn input_of(tool: &str, excerpt: &str) -> (String, Vec<String>) {
    let parsed: Option<serde_json::Value> = serde_json::from_str(excerpt).ok();
    let command = parsed
        .as_ref()
        .and_then(|value| value.get("command"))
        .and_then(serde_json::Value::as_str)
        .filter(|_| tool.eq_ignore_ascii_case("bash"));
    let (first, body): (String, Vec<String>) = match (command, &parsed) {
        (Some(command), _) => {
            let mut lines = command.lines().map(str::to_string);
            (lines.next().unwrap_or_default(), lines.collect())
        }
        (None, Some(value)) if value.is_object() || value.is_array() => {
            let pretty = serde_json::to_string_pretty(value).unwrap_or_default();
            match pretty.lines().count() {
                0 | 1 => (pretty, Vec::new()),
                _ => (String::new(), pretty.lines().map(str::to_string).collect()),
            }
        }
        _ => {
            let mut lines = excerpt.lines().map(str::to_string);
            (lines.next().unwrap_or_default(), lines.collect())
        }
    };
    let mut rest: Vec<String> = body.iter().map(|line| format!("    {line}")).collect();
    if rest.len() > INPUT_LINES {
        let more = rest.len() - INPUT_LINES;
        rest.truncate(INPUT_LINES);
        rest.push(format!("    \u{2026} ({more} more lines)"));
    }
    (first, rest)
}

/// A log entry as lines: its time and the first line of what it says (plain
/// words), then the rest of it, each under the first's words. The time is
/// quiet; the words take the entry's tone, and a fault's first line leads
/// with `fault_icon` (inside its mark), so colour is not its only cue.
fn log_lines(log: &v1::TopLog, of: &Of<'_>, fault_icon: &str) -> Vec<(String, Vec<Mark>)> {
    let seconds = log
        .time
        .as_ref()
        .map_or(0, |t| t.seconds)
        .rem_euclid(86_400);
    let clock = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    );
    let said = log
        .entry
        .as_ref()
        .map_or_else(String::new, |entry| text_of(entry, of));
    let tone = log.entry.as_ref().and_then(|entry| tone_of(entry, of));
    let mut lines = said.lines();
    let first = lines.next().unwrap_or_default();
    let first = match tone {
        Some(Tone::Fault) => format!("{fault_icon} {first}"),
        _ => first.to_string(),
    };
    let first = first.as_str();
    let indent = " ".repeat(clock.len() + 3);
    let words = |text: &str, at: usize| {
        tone.map(|tone| Mark {
            at,
            len: text.chars().count(),
            tone,
        })
    };
    let clock_mark = Mark {
        at: 2,
        len: clock.chars().count(),
        tone: Tone::Quiet,
    };
    let at = indent.len();
    let head = (
        format!("  {clock} {first}"),
        std::iter::once(clock_mark)
            .chain(words(first, at))
            .collect(),
    );
    std::iter::once(head)
        .chain(lines.map(|line| {
            (
                format!("{indent}{line}"),
                words(line, at).into_iter().collect(),
            )
        }))
        .collect()
}

#[cfg(test)]
thread_local! {
    /// How many frames this thread's screens built: what an idle loop must
    /// not keep building.
    pub(crate) static FRAMES_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "screen.test.rs"]
mod tests;
