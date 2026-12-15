//! The screen's loop: the watch's events and the person's keys in, frames
//! out. It is the one loop of both forms of the screen: the text seam
//! (frames as plain lines, keys named one a line) and the terminal
//! (ratatui and crossterm); only the [`Display`] and the keys' source
//! differ.
//!
//! The watch is pushed: the loop waits on it for a tick at a time so that a
//! key is never kept waiting, which is a local tick and no look at the
//! daemon. What the watch already holds is applied together, up to
//! [`BATCH`] events, before the frame is drawn, so a backlog is not replayed
//! frame by frame. The one thing looked for on a timer is a daemon to wait for.

#[cfg(any(test, feature = "test-support"))]
use std::io::Write;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use daemon_api_client::Backoff;
use daemon_proto::v1;

use crate::deck::{Deck, DeckFeed, DeckSource, Sort, Within};
use crate::error::CliFault;
#[cfg(any(test, feature = "test-support"))]
use crate::run::wrote;
use crate::run::{fault, Done, Failure};
use crate::screen::{Effect, Frame, Key, Screen};

/// How long the loop waits on the watch before it looks at the keys again.
pub(crate) const TICK: Duration = Duration::from_millis(50);
/// The most events one pass applies before it draws: a backlog the watch
/// already holds (every session's log, after the snapshot) is one frame, and
/// one that never runs dry cannot keep the keys waiting.
pub(crate) const BATCH: usize = 256;

/// When the screen next looks for a daemon to serve: after the shared
/// [`Backoff`], which a daemon found starts over.
struct Looks {
    backoff: Backoff,
    /// When the next look is due; none: now.
    at: Option<Instant>,
}

impl Looks {
    fn new(backoff: Backoff) -> Looks {
        Looks { backoff, at: None }
    }

    /// Whether a look is due at `now`.
    fn due(&self, now: Instant) -> bool {
        self.at.is_none_or(|at| now >= at)
    }

    /// A look was made at `now`: the next is one delay on.
    fn took(&mut self, now: Instant) {
        self.at = Some(now + self.backoff.next_delay());
    }

    /// A daemon was found: the delays begin again.
    fn found(&mut self) {
        self.backoff.restart();
    }

    /// The next look is due now (a person asked for it).
    fn at_once(&mut self) {
        self.at = None;
    }
}

/// What the person typed, before the screen has read it.
#[derive(Debug)]
pub enum Input {
    Key(Key),
    /// A line of the seam's input: a key's name, or the answer to a prompt.
    #[cfg(any(test, feature = "test-support"))]
    Line(String),
    /// The terminal is now this many columns by rows.
    Resize(u16, u16),
}

/// The system's clock, whole seconds since the epoch.
// Reads the system clock; the loop's tests give a display its own.
#[cfg_attr(test, mutants::skip)]
fn system_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Where a frame is drawn.
pub trait Display {
    /// The icon of the ask state this display can draw.
    fn icon(&self) -> &'static str {
        crate::screen::ICON_ASCII
    }

    /// The glyph that leads a fault's log line this display can draw.
    fn fault_icon(&self) -> &'static str {
        crate::screen::FAULT_ASCII
    }

    /// The time now, whole seconds since the epoch: the clock each row's
    /// timer counts to. The system's, unless a display stands one in.
    fn now(&self) -> i64 {
        system_now()
    }

    /// How many lines of input the loop has consumed so far. The text seam
    /// says it in every frame (`keys: <n>`), so a test that sent a key knows
    /// which frame is drawn after it was read; the real display ignores it.
    #[cfg(any(test, feature = "test-support"))]
    fn consumed(&mut self, _lines: usize) {}

    /// The size of the display now, in columns and rows, where it has one
    /// of its own to tell (the terminal's); the seam is told by its input.
    fn size(&self) -> Option<(u16, u16)> {
        None
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), Failure>;
}

/// Answering an ask, as the person at the screen: the `session answer` of it (the root composes it).
pub trait DeckAnswers {
    /// `ask` answered with `option` at once, its rule written first when
    /// the option is an `allow-always`'s; what to say of it (the rule and
    /// the file written, then), or why not.
    fn answer(&self, ask: &v1::Approval, option: &str) -> Result<String, String>;

    /// `text` sent to `session` (its full name) at `delivery`, as `session
    /// send` sends it: what to say of it, or why not.
    fn send(&self, _session: &str, _delivery: &str, _text: &str) -> Result<String, String> {
        Err("a message cannot be sent from here".to_string())
    }

    /// `title` set on `session` (its full name), as `session title` sets it.
    fn title(&self, _session: &str, _title: &str) -> Result<String, String> {
        Err("a title cannot be set from here".to_string())
    }

    /// What each agent of `project` (its parent name, `projects/<p>`) says it
    /// is for, as `agent list` reads it: each agent's id and description.
    fn agent_descriptions(&self, _project: &str) -> Result<Vec<(String, String)>, String> {
        Err("agents cannot be read from here".to_string())
    }

    /// `agent edit --description` of `agent` of `project` (its parent name).
    fn describe_agent(
        &self,
        _project: &str,
        _agent: &str,
        _description: &str,
    ) -> Result<String, String> {
        Err("an agent cannot be described from here".to_string())
    }

    /// `session title` of `session` (its full name).
    fn retitle(&self, _session: &str) -> Result<String, String> {
        Err("a session cannot be retitled from here".to_string())
    }

    /// `session close` of `session` (its full name).
    fn close(&self, _session: &str) -> Result<String, String> {
        Err("a session cannot be closed from here".to_string())
    }

    /// `session stop` of `session` (its full name).
    fn stop(&self, _session: &str) -> Result<String, String> {
        Err("a session cannot be stopped from here".to_string())
    }
}

/// Text frames, one after the other, each ended by a line `---`. The seam's
/// own clock runs `.1` seconds ahead of the system's (zero unless a
/// test-support build says otherwise), so a scenario reads a timer of hours
/// with no waiting.
#[cfg(any(test, feature = "test-support"))]
pub struct Frames<'a>(pub &'a mut dyn Write, pub i64, pub usize);

#[cfg(any(test, feature = "test-support"))]
impl Display for Frames<'_> {
    fn now(&self) -> i64 {
        system_now().saturating_add(self.1)
    }

    fn consumed(&mut self, lines: usize) {
        self.2 = lines;
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        // `keys: <n>` ends the frame, before its closing `---`.
        let text = frame.text();
        let body = text.strip_suffix("---\n").unwrap_or(&text);
        let text = format!("{body}keys: {}\n---\n", self.2);
        wrote(
            self.0
                .write_all(text.as_bytes())
                .and_then(|()| self.0.flush()),
        )
    }
}

fn scope_of(command: &Deck) -> String {
    match (&command.session, command.every()) {
        (Some(session), _) => session.rsplit('/').next().unwrap_or(session).to_string(),
        (None, true) => "every project".to_string(),
        (None, false) => "this project".to_string(),
    }
}

/// Run the screen of `command` over `source` until `q`, or the watch ends.
pub fn drive(
    command: &Deck,
    source: &dyn DeckSource,
    answers: &dyn DeckAnswers,
    keys: &Receiver<Input>,
    display: &mut dyn Display,
) -> Result<Done, Failure> {
    let sort = match &command.sort {
        Some(word) => Some(Sort::of(Some(word))?),
        None => None,
    };
    let mut screen = Screen::new(&scope_of(command), sort)
        .with_ended(command.ended)
        .with_home(&source.home())
        .with_icon(display.icon())
        .with_fault_icon(display.fault_icon());
    if let Some((width, height)) = display.size() {
        screen.resize(width, height);
    }
    let mut feed: Option<Box<dyn DeckFeed>> = None;
    let mut looks = Looks::new(source.backoff());
    let mut idle = 0;
    let mut drawn = String::new();
    let mut taken = 0usize;
    let mut told = 0usize;
    // What was last built a frame for: a loop that nothing has moved since
    // builds no frame, so an idle screen does no work as the ticks pass.
    let mut built_at: Option<i64> = None;
    let mut dirty = true;
    loop {
        if let Some(stop) = source.stopped() {
            return Err(stop);
        }
        let now = display.now();
        screen.tick(now);
        if built_at != Some(now) {
            dirty = true;
        }
        while let Ok(input) = keys.try_recv() {
            taken += 1;
            let Some(key) = key_of(input, &mut screen) else {
                continue;
            };
            let effect = screen.key(key);
            if matches!(effect, Some(Effect::Reopen)) {
                feed = None;
                looks.at_once();
                continue;
            }
            let Some(answered) = acted(effect, &mut screen, answers) else {
                return Ok(Done::default());
            };
            heard_agents(&mut screen, answers);
            if answered {
                // An answer takes as long as the daemon does, and keys typed
                // meanwhile wait here. What it said is drawn before the next
                // key, which clears it, is read: the person always sees why.
                break;
            }
        }
        match feed.as_mut() {
            Some(open) => match drained(open.as_mut(), &mut screen, &mut idle) {
                Drained::Idle => {}
                Drained::Open => dirty = true,
                Drained::Reopen => {
                    feed = None;
                    looks.at_once();
                    dirty = true;
                }
                Drained::Broke => {
                    feed = None;
                    screen.wait();
                    dirty = true;
                }
                Drained::Ended => return Ok(Done::default()),
            },
            None => {
                if looks.due(Instant::now()) {
                    looks.took(Instant::now());
                    dirty = true;
                    match open_watch(command, source, &screen)? {
                        Some(open) => {
                            looks.found();
                            feed = Some(open);
                        }
                        None => screen.wait(),
                    }
                } else {
                    std::thread::sleep(TICK);
                }
            }
        }
        if !dirty && taken == told {
            continue;
        }
        dirty = false;
        built_at = Some(now);
        let mut frame = screen.frame();
        // The bell is news, not state: the text compared is the frame's
        // without it, so a bell never makes a frame that changed nothing
        // else a different one, and is rung in the frame drawn for it.
        let text = frame.text();
        if screen.ready() {
            frame.bell = screen.take_bell();
            // A line read is drawn for, though it changed nothing on the
            // screen, so what the seam says it consumed is always news.
            if frame.bell || text != drawn || taken != told {
                #[cfg(any(test, feature = "test-support"))]
                display.consumed(taken);
                display.draw(&frame)?;
                drawn = text;
                told = taken;
            }
        }
    }
}

/// A watch opened on the daemon, or none while no daemon serves.
fn open_watch(
    command: &Deck,
    source: &dyn DeckSource,
    screen: &Screen,
) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
    // One watch carries every session's log, so the person moves between
    // sessions without it being opened again.
    let ended = screen.shows_ended();
    let make = |scope: &str, here: &str| {
        let mut request = command.request(scope, here)?;
        request.all_logs = true;
        request.ended = ended;
        Ok(request)
    };
    source.open(command.every(), &make)
}

/// The key an input is, or none when it is no key: a resize (a terminal's
/// event or the seam's line) is told to the screen. Either way it was read,
/// so the next frame is drawn though the model's text may not have changed.
fn key_of(input: Input, screen: &mut Screen) -> Option<Key> {
    #[cfg(any(test, feature = "test-support"))]
    let input = match input {
        Input::Line(line) => match resized(&line) {
            Some((width, height)) => Input::Resize(width, height),
            None => Input::Line(line),
        },
        other => other,
    };
    match input {
        Input::Key(key) => Some(key),
        Input::Resize(width, height) => {
            screen.resize(width, height);
            None
        }
        #[cfg(any(test, feature = "test-support"))]
        Input::Line(line) if screen.prompting() => Some(Key::Text(line)),
        #[cfg(any(test, feature = "test-support"))]
        Input::Line(line) => Key::named(line.trim()),
    }
}

/// The size a seam line `resize <columns>x<rows>` names.
#[cfg(any(test, feature = "test-support"))]
fn resized(line: &str) -> Option<(u16, u16)> {
    let (width, height) = line.strip_prefix("resize ")?.trim().split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// How a pass over the watch left it.
enum Drained {
    /// Nothing came: the screen is as it was.
    Idle,
    /// Events were applied.
    Open,
    /// An idle watch to be opened again.
    Reopen,
    Broke,
    Ended,
}

/// One pass over the watch: wait a tick for its first event, then apply
/// what it already holds, up to [`BATCH`], so one frame is drawn for them.
fn drained(open: &mut dyn DeckFeed, screen: &mut Screen, idle: &mut u32) -> Drained {
    let mut wait = TICK;
    for _ in 0..BATCH {
        match open.within(wait) {
            Within::Event(event) => {
                *idle = 0;
                screen.apply(*event);
                // What is already waiting, never a wait.
                wait = Duration::ZERO;
            }
            // Only the wait for a first event is idleness; the end of a
            // drain is the backlog's.
            Within::Idle if wait == TICK => {
                *idle += 1;
                if open.reopened_when_idle() && *idle >= 10 {
                    *idle = 0;
                    return Drained::Reopen;
                }
                return Drained::Idle;
            }
            Within::Idle => return Drained::Open,
            Within::Broke(_) => return Drained::Broke,
            Within::Ended => return Drained::Ended,
        }
    }
    Drained::Open
}

/// What a key's effect asks of the daemon, and whether the screen should
/// draw what came of it before reading more keys; none: the person quit.
fn acted(effect: Option<Effect>, screen: &mut Screen, answers: &dyn DeckAnswers) -> Option<bool> {
    Some(match effect {
        Some(Effect::Quit) => return None,
        Some(Effect::Choose { ask, option }) => {
            said(screen, answers.answer(&ask, &option));
            true
        }
        Some(Effect::Send {
            session,
            delivery,
            text,
        }) => {
            said(screen, answers.send(&session, &delivery, &text));
            true
        }
        Some(Effect::Title { session, title }) => {
            said(screen, answers.title(&session, &title));
            true
        }
        Some(Effect::AgentDescription {
            project,
            agent,
            description,
        }) => {
            let parent = parent_of(&project);
            said(
                screen,
                answers.describe_agent(&parent, &agent, &description),
            );
            screen.agents_forget(&project);
            heard_agents(screen, answers);
            true
        }
        Some(Effect::Retitle { session }) => {
            said(screen, answers.retitle(&session));
            true
        }
        Some(Effect::Close { session }) => {
            said(screen, answers.close(&session));
            true
        }
        Some(Effect::Stop { session }) => {
            said(screen, answers.stop(&session));
            true
        }
        Some(Effect::Reopen) | None => false,
    })
}

/// The parent name of the project `short` (`projects/<p>`).
fn parent_of(short: &str) -> String {
    format!("projects/{short}")
}

/// The agents the details need, read once for the project they are of; one
/// that cannot be read is said, and not asked for again until a write.
fn heard_agents(screen: &mut Screen, answers: &dyn DeckAnswers) {
    let Some(project) = screen.agents_wanted() else {
        return;
    };
    match answers.agent_descriptions(&parent_of(&project)) {
        Ok(agents) => screen.agents_heard(&project, agents),
        Err(why) => {
            screen.say(&why);
            screen.agents_heard(&project, Vec::new());
        }
    }
}

fn said(screen: &mut Screen, answered: Result<String, String>) {
    match answered {
        Ok(text) | Err(text) => screen.say(&text),
    }
}

/// The failure of a terminal that would not draw.
pub fn drawing(e: &std::io::Error) -> Failure {
    fault(CliFault::Output {
        ext_err_txt: e.to_string(),
    })
}

#[cfg(test)]
#[path = "screen_run.test.rs"]
mod tests;
