//! The `deck` noun (DRAFT): what the user's daemon hosts, live.
//!
//! ```text
//! ctxloom deck [<session> [--tree]] [--here] [--format json|text]
//!             [--state <s>]... [--agent <a>]... [--profile <p>]... [--tag <t>]...
//!             [--engine <e>]... [--owner <harp>]... [--sort <column>[:asc|desc]]
//!             [--log <harp>]
//! ```
//!
//! A client of the daemon's `WatchTop`. With `--format json` (the default
//! off a terminal) it prints each message of the watch as one envelope a
//! line, its `value` the event, the first a snapshot, until it is stopped. It never starts a daemon: while
//! none serves it says `waiting` once and waits, and a daemon lost under the
//! stream puts it back to waiting; the next daemon's snapshot is the truth.
//! Filtering and scope are the daemon's; the snapshot's order is this
//! command's. The full-screen form is not built.

use std::io::Write;

use clap::{Args, Command};
use ctxloom_presentation::{as_v2, Speaker};
use daemon_proto::{v1, v2};
use presentation::Format;
use sessions_application::{State, STATES};

use crate::error::CliFault;
use crate::run::{fault, lift_failure, wrote, Done, Failure};

/// Where `--sort` may sort.
const COLUMNS: [&str; 7] = [
    "name", "state", "agent", "profile", "engine", "owner", "started",
];

/// How many ticks a watch with nothing to say waits before one opened where
/// no project is yet is opened again.
const REOPEN_AFTER_TICKS: usize = 10;

/// The `deck` noun, shaped for mounting on the command line.
pub fn deck_noun() -> Command {
    Deck::augment_args(Command::new("deck"))
        .about("Watch your sessions live: their state, their permission asks and their log")
        .after_help(
            "Examples:\n  ctxloom deck\n  ctxloom deck --format json --agent reviewer\n  ctxloom deck brisk-copper-moth --format json\n  ctxloom deck amber-quiet-heron --tree --format json",
        )
}

/// The `deck` command.
#[derive(Args, Clone, Debug)]
pub struct Deck {
    /// A session to watch, by its harp or its full name; none, every session of every project
    #[arg(value_name = "SESSION")]
    pub session: Option<String>,
    /// With a session: it and everything under it
    #[arg(long)]
    pub tree: bool,
    /// Every project's sessions (the default; accepted, and says nothing more)
    #[arg(long, conflicts_with = "here")]
    pub all: bool,
    /// Only the sessions of the project the command is run in
    #[arg(long)]
    pub here: bool,
    /// Include the internal one-shots' sessions (titlers, distills), left out by default
    #[arg(long)]
    pub oneshots: bool,
    /// Include the ended sessions, left out by default; `e` turns them on and off (with --state, that decides)
    #[arg(long)]
    pub ended: bool,
    /// Only sessions in this state: live, ended, unknown (default: all but ended)
    #[arg(long, value_name = "STATE")]
    pub state: Vec<String>,
    /// Only sessions of this agent
    #[arg(long, value_name = "AGENT")]
    pub agent: Vec<String>,
    /// Only sessions of this profile
    #[arg(long, value_name = "PROFILE")]
    pub profile: Vec<String>,
    /// Only sessions whose profiles loaded this bundle
    #[arg(long, value_name = "BUNDLE")]
    pub tag: Vec<String>,
    /// Only sessions on this engine
    #[arg(long, value_name = "ENGINE")]
    pub engine: Vec<String>,
    /// Only the direct children of this session
    #[arg(long, value_name = "HARP")]
    pub owner: Vec<String>,
    /// Order the snapshot by a column: name, state, agent, profile, engine, owner, started
    #[arg(long, value_name = "COLUMN")]
    pub sort: Option<String>,
    /// Follow this session's log as well
    #[arg(long, value_name = "HARP")]
    pub log: Option<String>,
}

/// What a watch gave within a wait.
pub enum Within {
    /// Nothing came in the time.
    Idle,
    /// An event came.
    Event(Box<v1::TopEvent>),
    /// The watch broke: the daemon is gone.
    Broke(Box<Failure>),
    /// The watch ended.
    Ended,
}

/// An open watch's events, as the daemon pushes them.
pub trait DeckFeed {
    /// The next event; `None` once the watch ended, an error once it broke
    /// (the daemon gone).
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>>;

    /// The next event, if it comes within `wait`. The screen waits on the
    /// watch a tick at a time so a key is never kept waiting. The default
    /// waits for it.
    /// Whether a watch that says nothing is to be opened again after a
    /// while: one opened where no project is yet, which a project made
    /// there later is the daemon's to list.
    fn reopened_when_idle(&self) -> bool {
        false
    }

    fn within(&mut self, wait: std::time::Duration) -> Within {
        let _ = wait;
        match self.next() {
            Some(Ok(event)) => Within::Event(Box::new(event)),
            Some(Err(failure)) => Within::Broke(Box::new(failure)),
            None => Within::Ended,
        }
    }
}

/// Where a watch is opened.
pub trait DeckSource {
    /// The person's home directory, which a project's root is shown under
    /// as `~`; empty where none is known.
    fn home(&self) -> String {
        String::new()
    }

    /// Open the watch `make` builds, given the scope's parent (every
    /// project's under `all`) and the project the command is in, which
    /// names a session given by its harp alone (empty where it is in none);
    /// `None` when no daemon serves now. It starts
    /// none.
    fn open(
        &self,
        all: bool,
        make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure>;

    /// Wait a little for a daemon to serve.
    fn wait(&self);

    /// The delays between the screen's looks for a daemon to serve, computed
    /// from the most this command waits for one.
    fn backoff(&self) -> daemon_api_client::Backoff;

    /// The command was asked to stop (a signal heard): how it ends.
    fn stopped(&self) -> Option<Failure> {
        None
    }
}

impl Deck {
    /// Whether the watch is of every project's sessions: it is, unless it
    /// names a session (which names its own project) or asks for `--here`.
    pub fn every(&self) -> bool {
        !self.here && self.session.is_none()
    }

    /// The usage a watch cannot be opened with, refused before a daemon is
    /// asked.
    fn usage(&self) -> Result<(), Failure> {
        if self.tree && self.session.is_none() {
            return Err(fault(CliFault::DeckTreeWithoutSession));
        }
        if (self.all || self.here) && self.session.is_some() {
            return Err(fault(CliFault::DeckAllWithSession));
        }
        self.states()?;
        Sort::of(self.sort.as_deref()).map(|_| ())
    }

    /// The `--state` words as the API's states: a word that is no state is
    /// refused here, before any daemon is reached.
    fn states(&self) -> Result<Vec<i32>, Failure> {
        self.state
            .iter()
            .map(|word| {
                State::parse(word)
                    .ok_or_else(|| {
                        fault(CliFault::BadState {
                            value: word.clone(),
                            states: STATES.join(", "),
                        })
                    })
                    .map(|state| match state {
                        State::Live => v1::session::State::Live,
                        State::Ended => v1::session::State::Ended,
                        State::Unknown => v1::session::State::Unknown,
                    } as i32)
            })
            .collect()
    }

    /// The request, its scope under `scope` (a project's name, or every
    /// project's) and a session named by its harp alone `here`'s.
    pub(crate) fn request(&self, scope: &str, here: &str) -> Result<v1::WatchTopRequest, Failure> {
        let states = self.states()?;
        let named = |word: &str| match word.starts_with("projects/") {
            true => word.to_string(),
            false => format!("{here}/sessions/{word}"),
        };
        let (parent, session) = match &self.session {
            Some(word) => {
                let name = named(word);
                let project = name.split("/sessions/").next().unwrap_or(scope).to_string();
                (project, name)
            }
            None => (scope.to_string(), String::new()),
        };
        let log_session = self.log.as_deref().map(named).unwrap_or_default();
        Ok(v1::WatchTopRequest {
            parent,
            session,
            subtree: self.tree,
            states,
            agents: self.agent.clone(),
            profiles: self.profile.clone(),
            tags: self.tag.clone(),
            engines: self.engine.clone(),
            owners: self.owner.clone(),
            log_session,
            all_logs: false,
            oneshots: self.oneshots,
            ended: self.ended,
            ..Default::default()
        })
    }
}

/// The terminal `deck` draws on.
///
/// The person's own is always there. The scripted one, a terminal a test
/// stands in (frames as plain text, keys named a line each on stdin), is
/// compiled only into a test build: the shipped binary cannot reach it
/// (`seam_is_compiled_only_for_tests` holds each item of it behind the gate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeckTerminal {
    Real,
    /// Frames as plain text on the output, keys named a line each on stdin.
    #[cfg(any(test, feature = "test-support"))]
    Scripted,
}

/// The scripted terminal: frames as plain text on `out`, keys named a line
/// each on stdin.
#[cfg(any(test, feature = "test-support"))]
fn scripted(
    command: &Deck,
    source: &dyn DeckSource,
    answers: &dyn crate::screen_run::DeckAnswers,
    look: crate::tui::Look,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    use std::sync::mpsc::channel;

    use crate::screen_run::{drive, Frames, Input};

    let (send, keys) = channel();
    // Keys are named one a line; a thread of its own, since the loop
    // never waits on them.
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if send.send(Input::Line(line)).is_err() {
                return;
            }
        }
    });
    drive(
        command,
        source,
        answers,
        &keys,
        &mut Frames(out, look.ahead, 0),
    )
}

/// The screen on the person's own terminal.
fn on_terminal(
    command: &Deck,
    source: &dyn DeckSource,
    answers: &dyn crate::screen_run::DeckAnswers,
    look: crate::tui::Look,
) -> Result<Done, Failure> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use crate::screen_run::drive;

    let stop = Arc::new(AtomicBool::new(false));
    let keys = crate::tui::keys(&stop);
    let mut terminal = crate::tui::Tui::take(look)?;
    let done = drive(command, source, answers, &keys, &mut terminal);
    stop.store(true, Ordering::Relaxed);
    done
}

/// The order of a snapshot's sessions: a column and a direction.
#[derive(Clone, Debug)]
pub struct Sort {
    column: &'static str,
    descending: bool,
}

impl Sort {
    /// `word`, `<column>[:asc|desc]`; none, the latest started first.
    pub fn of(word: Option<&str>) -> Result<Sort, Failure> {
        let Some(word) = word else {
            return Ok(Sort {
                column: "started",
                descending: true,
            });
        };
        let (name, direction) = match word.split_once(':') {
            Some((name, direction)) => (name, Some(direction)),
            None => (word, None),
        };
        let column = COLUMNS.iter().find(|column| **column == name).copied();
        let descending = match (direction, name) {
            (Some("desc"), _) => true,
            (Some("asc"), _) | (None, _) if name != "started" => false,
            _ => direction != Some("asc"),
        };
        match (column, direction) {
            (Some(column), None | Some("asc" | "desc")) => Ok(Sort { column, descending }),
            _ => Err(fault(CliFault::DeckSortColumn {
                value: word.to_string(),
                columns: COLUMNS.join(", "),
            })),
        }
    }

    /// The first column, ascending: where the screen's `s` starts.
    pub fn first() -> Sort {
        Sort {
            column: COLUMNS[0],
            descending: false,
        }
    }

    /// The next column in turn, ascending.
    pub fn next(&self) -> Sort {
        let at = COLUMNS.iter().position(|c| *c == self.column).unwrap_or(0);
        Sort {
            column: COLUMNS[(at + 1) % COLUMNS.len()],
            descending: false,
        }
    }

    /// The same column the other way.
    pub fn reversed(&self) -> Sort {
        Sort {
            column: self.column,
            descending: !self.descending,
        }
    }

    /// `column:direction`, as the header names it.
    pub fn word(&self) -> String {
        let direction = if self.descending { "desc" } else { "asc" };
        format!("{}:{direction}", self.column)
    }

    /// `sessions`, ordered; ties by name.
    pub fn order(&self, sessions: &mut [v1::Session]) {
        let last = |name: &str| name.rsplit('/').next().unwrap_or_default().to_string();
        let key = |session: &v1::Session| -> (String, String) {
            let text = match self.column {
                "name" => crate::screen::label_of(session).to_lowercase(),
                "state" => format!("{:03}", session.state),
                "agent" => session.agent.clone(),
                "profile" => session.profiles.first().cloned().unwrap_or_default(),
                "engine" => session.engine.clone(),
                "owner" => last(&session.owner),
                _ => format!(
                    "{:020}",
                    session.start_time.as_ref().map_or(0, |at| at.seconds)
                ),
            };
            (text, last(&session.name))
        };
        sessions.sort_by(|a, b| match self.descending {
            false => key(a).cmp(&key(b)),
            true => key(b).cmp(&key(a)),
        });
    }
}

fn waiting() -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Waiting(v1::TopWaiting {
            reason: "no ctxloom daemon is serving".to_string(),
        })),
    }
}

/// One message as one line: an envelope whose value it is.
fn emit(event: &v1::TopEvent, speaker: &Speaker<'_>, out: &mut dyn Write) -> Result<(), Failure> {
    wrote(
        speaker
            .answer(
                out,
                &as_v2::<v2::WatchTopResponse>(event).map_err(lift_failure)?,
                |_| Ok(()),
            )
            .and_then(|()| out.flush()),
    )
}

/// Whether a screen can be drawn where `deck` is run: `--format text` is a
/// screen, and wants a terminal.
pub fn needs_terminal(format: Format, terminal: bool) -> Result<(), CliFault> {
    match (format, terminal) {
        (Format::Text, false) => Err(CliFault::DeckNeedsTerminal),
        _ => Ok(()),
    }
}

/// A snapshot said as what it holds, each session changed and each ask asked.
fn said_as_changes(
    snapshot: v1::TopSnapshot,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    for session in snapshot.sessions {
        emit(
            &v1::TopEvent {
                event: Some(v1::top_event::Event::SessionChanged(
                    v1::TopSessionChanged {
                        session: Some(session),
                    },
                )),
            },
            speaker,
            out,
        )?;
    }
    for approval in snapshot.approvals {
        emit(
            &v1::TopEvent {
                event: Some(v1::top_event::Event::ApprovalAsked(v1::TopApprovalAsked {
                    approval: Some(approval),
                })),
            },
            speaker,
            out,
        )?;
    }
    Ok(())
}

/// Run `deck` on `source`: its lines to `out`, until the watch ends; at a
/// terminal, the screen. A person at the screen answers asks through
/// `answers`; `terminal` is the terminal drawn on (a test may stand one in);
/// `look` is how a real terminal is drawn
/// (colour, icon; the json stream and the seam never use it).
pub fn deck(
    command: &Deck,
    source: &dyn DeckSource,
    answers: &dyn crate::screen_run::DeckAnswers,
    speaker: &Speaker<'_>,
    (at_terminal, terminal, look): (bool, DeckTerminal, crate::tui::Look),
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let format = speaker.format();
    if format == Format::Text {
        needs_terminal(format, at_terminal).map_err(fault)?;
        command.usage()?;
        return match terminal {
            DeckTerminal::Real => on_terminal(command, source, answers, look),
            #[cfg(any(test, feature = "test-support"))]
            DeckTerminal::Scripted => scripted(command, source, answers, look, out),
        };
    }
    command.usage()?;
    let sort = Sort::of(command.sort.as_deref())?;
    let make = |scope: &str, here: &str| command.request(scope, here);
    let mut said_waiting = false;
    let mut said_nothing = false;
    // The watch was opened again where a project may have been made: what it
    // lists first is what was pushed since, not a new picture.
    let mut reopened = false;
    loop {
        if let Some(stop) = source.stopped() {
            return Err(stop);
        }
        let Some(mut feed) = source.open(command.every(), &make)? else {
            if !said_waiting {
                emit(&waiting(), speaker, out)?;
                said_waiting = true;
            }
            source.wait();
            continue;
        };
        let mut idle = 0;
        loop {
            if let Some(stop) = source.stopped() {
                return Err(stop);
            }
            match feed.within(crate::screen_run::TICK) {
                Within::Idle => {
                    idle += 1;
                    if feed.reopened_when_idle() && idle >= REOPEN_AFTER_TICKS {
                        reopened = true;
                        break;
                    }
                }
                Within::Event(mut event) => {
                    if let Some(v1::top_event::Event::Snapshot(snapshot)) = event.event.as_mut() {
                        sort.order(&mut snapshot.sessions);
                        // Nothing again, where nothing was said: not said twice.
                        let empty = snapshot.sessions.is_empty() && snapshot.approvals.is_empty();
                        if empty && said_nothing {
                            continue;
                        }
                        said_nothing = empty;
                        if std::mem::take(&mut reopened) && !empty {
                            said_as_changes(std::mem::take(snapshot), speaker, out)?;
                            continue;
                        }
                    }
                    emit(&event, speaker, out)?;
                }
                // The daemon is gone: waiting again, said once.
                Within::Broke(_) => {
                    emit(&waiting(), speaker, out)?;
                    said_waiting = true;
                    break;
                }
                Within::Ended => return Ok(Done::default()),
            }
        }
    }
}

#[cfg(test)]
#[path = "deck.test.rs"]
mod tests;
