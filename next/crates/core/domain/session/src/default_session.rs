//! DefaultSession: the state of one session and what it decides, as `sessions-design.md` says it. Every decision is a pure function of
//! the state, the input and the moment `now` (the time at which it is recorded, which the caller gives) and returns the events it
//! records; the fold is the one place where the state changes. No clock, no thread, no I/O.

use std::time::Duration;

use angzarr_embedded::Timestamp;
use words_v2::domain::{
    Ending, Kind, Launch, Message, Opening, RefusedWhy, Setup, StartWhy, Waits,
};

use crate::domain::*;
use words_v2::{apply_by_fold, emits, plus};

/// The most messages that a session holds owed at once; one more is refused as too much waiting. `[inferred]`
pub const MAX_OWED: usize = 1000;
/// How often the model is asked for one title: once, and once more after a limit (Workers). `[inferred]`: the session counts.
const MAX_TITLE_TRIES: u32 = 2;
/// How often a start may be made again for a server that differs, one after the other. The page says three at most.
pub const SERVER_TRIES: u32 = 3;
/// How often the runner of one run may be found lost before the session gives up on it.
pub const LOST_TRIES: u32 = 3;
/// The times of a start before a start of this session has told them, in seconds. A session that began by a typed clear has had no start
/// of its own, and its run can crash: so the waits after a crash are needed here, too (the review thought not). `[inferred]`
const DEFAULT_START: u32 = 120;
/// An alarm that comes later than this after the moment it was set for says that nobody could hear when it was due: the daemon was away
/// or the computer slept (SESSION-START-001). `[inferred]`, in seconds.
const LATE_BY: u32 = 10;
const DEFAULT_STOP: u32 = 10;
const DEFAULT_SETTLE: u32 = 60;
const DEFAULT_FIRST_RETRY: u32 = 5;
const DEFAULT_LONGEST_RETRY: u32 = 300;
const DEFAULT_GIVE_UP_AFTER: u32 = 86_400;

/// The events that are recorded a second time with only the later end (SESSION-START-001): the run and the new end, nothing else.
impl StartWanted {
    fn once_more(run: &str, until: Timestamp) -> Self {
        StartWanted {
            run: run.to_owned(),
            why: StartWhy::First,
            opening: empty_opening(),
            setup: Setup::default(),
            yes: false,
            may_miss: false,
            conversation: String::new(),
            resumes_cut_turn: false,
            until,
            again: true,
        }
    }
}

impl StartMade {
    fn once_more(run: &str, until: Timestamp) -> Self {
        StartMade {
            launch: Launch {
                run: run.to_owned(),
                why: StartWhy::First,
                conversation: String::new(),
                owed: Vec::new(),
                given_before: Vec::new(),
                guidance: Vec::new(),
                commands: Vec::new(),
                skills: Vec::new(),
                hooks: Vec::new(),
                denied: Vec::new(),
                servers: Vec::new(),
                program: String::new(),
                model: String::new(),
                effort: String::new(),
                permissions: String::new(),
                resumes_cut_turn: false,
                program_titles: false,
                model_for_titles: false,
                place: Default::default(),
                waits: Default::default(),
                missing: Vec::new(),
                ways: Vec::new(),
                titled: false,
                trusted: false,
                library_home: String::new(),
                leave_out: Vec::new(),
                project_gave: Vec::new(),
                opening: empty_opening(),
            },
            until,
            again: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Resting,
    Making,
    Starting,
    Running,
    Ending,
    Settling,
    Waiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    Stop,
    Clear,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeadlineKind {
    Making,
    Start,
    Stop,
    Settle,
}

#[derive(Clone, Debug, PartialEq)]
struct Owed {
    message: Message,
    /// Handed over once to an agent that did not answer it.
    given_before: bool,
    /// Taken after a stop was asked: the stop did not cut it on purpose.
    after_stop: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Streak {
    cause: Cause,
    count: u32,
    since: Timestamp,
}

/// One session: what it holds in mind, as its page lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefaultSession {
    opened: bool,
    over: bool,
    opening: Option<Opening>,
    setup: Setup,
    yes: bool,
    may_miss: bool,
    sleeps: bool,
    conversation: String,
    owed: Vec<Owed>,
    phase: Phase,
    run: String,
    runs_made: u32,
    /// Why the start that is being made is wanted, and the conversation it goes on with.
    making_why: Option<StartWhy>,
    making_conversation: String,
    awaited: Option<Wait>,
    run_stopping: bool,
    streak: Option<Streak>,
    waits: Option<Waits>,
    program_titles: bool,
    model_for_titles: bool,
    first_words: String,
    title: String,
    title_by_hand: bool,
    title_wanted: bool,
    title_called: Option<Timestamp>,
    title_again: Option<Timestamp>,
    /// How often the model was asked for the title that is wanted: it is asked twice at most.
    title_tries: u32,
    planned: Option<Timestamp>,
    start_awaited: Option<(StartWhy, bool, bool)>,
    cut_turn: bool,
    deadline: Option<(DeadlineKind, Timestamp)>,
    lost_count: u32,
    unsettled: bool,
    server_differs: u32,
    upgrades: u32,
}

fn run_number(run: &str) -> u32 {
    run.rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// What a start's reason does to the ends in a row: a person or a message begins afresh.
fn begins_afresh(why: StartWhy) -> bool {
    !matches!(
        why,
        StartWhy::Restart | StartWhy::Limit | StartWhy::Upgrade | StartWhy::Server
    )
}

fn counts(cause: Cause) -> bool {
    matches!(
        cause,
        Cause::Crash | Cause::Limit | Cause::Upgrade | Cause::Server | Cause::AskUnanswered
    )
}

words_v2::tx!(DefaultSession, SessionEvent);

impl DefaultSession {
    /// The session's state after `events`, in order.
    pub fn folded(events: impl IntoIterator<Item = SessionEvent>) -> Self {
        let mut s = Self::default();
        for event in events {
            s.fold(&event);
        }
        s
    }

    // ---- the fold

    /// Folds one event.
    pub fn fold(&mut self, event: &SessionEvent) {
        match event {
            SessionEvent::SessionOpened(e) => self.fold_opened(e),
            SessionEvent::MessageTaken(e) => self.fold_taken(e),
            SessionEvent::StartWanted(e) => self.fold_start_wanted(e),
            SessionEvent::StartAwaited(e) => {
                self.start_awaited = Some((e.why, e.yes, e.may_miss));
                self.sleeps = false;
            }
            SessionEvent::StartMade(e) => self.fold_start_made(e),
            SessionEvent::StartRefused(_) => {
                self.phase = Phase::Resting;
                self.run.clear();
                self.sleeps = true;
                self.streak = None;
                self.deadline = None;
                self.server_differs = 0;
                self.upgrades = 0;
            }
            SessionEvent::RunTakenOver(e) => {
                self.phase = Phase::Running;
                self.run = e.run.clone();
                self.runs_made = self.runs_made.max(run_number(&e.run));
                self.conversation = e.conversation.clone();
                self.planned = None;
                self.deadline = None;
                self.making_why = None;
            }
            SessionEvent::RunStarted(e) => {
                self.conversation = e.conversation.clone();
                if self.phase == Phase::Starting {
                    self.phase = Phase::Running;
                }
                if matches!(self.deadline, Some((DeadlineKind::Start, _))) {
                    self.deadline = None;
                }
            }
            SessionEvent::ModelChosen(e) => {
                self.setup.model = e.model.clone();
                if !e.effort.is_empty() {
                    self.setup.effort = e.effort.clone();
                }
            }
            SessionEvent::MessagesSettled(e) => {
                self.owed.retain(|o| !e.ids.contains(&o.message.id));
                self.streak = None;
            }
            SessionEvent::StopAsked(e) => self.fold_stop_asked(e),
            SessionEvent::ClearAsked(_) => self.fold_asked(Wait::Clear, None),
            SessionEvent::EndAsked(e) => self.fold_asked(Wait::End, Some(e.until)),
            SessionEvent::RunnerEndWanted(_) => self.phase = Phase::Ending,
            // Once more: only the later end, and nothing is counted.
            SessionEvent::RunnerLost(e) if e.again => {
                self.deadline = Some((DeadlineKind::Settle, e.until));
            }
            SessionEvent::RunnerLost(e) => {
                self.phase = Phase::Settling;
                self.lost_count += 1;
                self.unsettled = false;
                self.deadline = Some((DeadlineKind::Settle, e.until));
            }
            SessionEvent::RunEnded(e) => self.fold_run_ended(e),
            SessionEvent::SessionGivenUp(e) => {
                self.sleeps = true;
                self.streak = None;
                self.phase = Phase::Resting;
                self.planned = None;
                self.deadline = None;
                if e.why != GiveUpWhy::KeptCrashing {
                    self.unsettled = true;
                } else {
                    self.run.clear();
                }
            }
            SessionEvent::SessionEnded(_) => self.over = true,
            SessionEvent::TitleWanted(e) => {
                // A wish that comes while one is open is the next try of it.
                if !self.title_wanted {
                    self.title_tries = 0;
                }
                self.title_wanted = true;
                self.title_by_hand = false;
                self.title_called = None;
                self.title_again = None;
                if !e.beginning.is_empty() {
                    self.first_words = e.beginning.clone();
                }
            }
            SessionEvent::TitleCalled(e) => {
                self.title_called = Some(e.until);
                self.title_tries += 1;
            }
            SessionEvent::TitleSet(e) => {
                self.title = e.title.clone();
                self.title_by_hand = e.by == TitleBy::Person;
                self.title_wanted = false;
                self.title_called = None;
                self.title_again = None;
            }
            SessionEvent::TitleFailed(e) => self.fold_title_failed(e),
        }
    }

    fn fold_title_failed(&mut self, e: &TitleFailed) {
        self.title_called = None;
        if e.never {
            self.title_wanted = false;
            self.title_again = None;
        } else {
            self.title_again = Some(e.again);
        }
    }

    fn fold_opened(&mut self, e: &SessionOpened) {
        self.opened = true;
        self.opening = Some(e.opening.clone());
        self.setup = e.setup.clone();
        self.yes = e.yes;
        self.may_miss = e.may_miss;
        self.sleeps = e.sleeps;
        if !e.run_goes_on.is_empty() {
            self.phase = Phase::Running;
            self.run = e.run_goes_on.clone();
            self.runs_made = run_number(&e.run_goes_on);
        }
    }

    fn fold_taken(&mut self, e: &MessageTaken) {
        if self.first_words.is_empty() {
            self.first_words = beginning(&e.message.text);
        }
        if e.message.may_wake {
            self.sleeps = false;
        }
        self.owed.push(Owed {
            message: e.message.clone(),
            given_before: false,
            after_stop: self.run_stopping,
        });
    }

    fn fold_start_wanted(&mut self, e: &StartWanted) {
        if e.again {
            self.deadline = Some((DeadlineKind::Making, e.until));
            return;
        }
        self.phase = Phase::Making;
        self.run = e.run.clone();
        self.runs_made = self.runs_made.max(run_number(&e.run));
        self.planned = None;
        self.start_awaited = None;
        self.sleeps = false;
        self.yes = e.yes;
        self.may_miss = e.may_miss;
        self.making_why = Some(e.why);
        self.making_conversation = e.conversation.clone();
        self.deadline = Some((DeadlineKind::Making, e.until));
        if begins_afresh(e.why) {
            self.streak = None;
        }
    }

    fn fold_start_made(&mut self, e: &StartMade) {
        if e.again {
            self.deadline = Some((DeadlineKind::Start, e.until));
            return;
        }
        self.phase = Phase::Starting;
        self.waits = e.launch.waits.clone().into();
        self.program_titles = e.launch.program_titles;
        self.model_for_titles = e.launch.model_for_titles;
        if self.setup.program.is_empty() {
            self.setup = Setup {
                program: e.launch.program.clone(),
                model: e.launch.model.clone(),
                effort: e.launch.effort.clone(),
            };
        }
        self.deadline =
            (e.until != Timestamp::UNIX_EPOCH).then_some((DeadlineKind::Start, e.until));
    }

    fn fold_stop_asked(&mut self, e: &StopAsked) {
        self.sleeps = true;
        self.yes = false;
        self.may_miss = false;
        self.planned = None;
        self.start_awaited = None;
        self.cut_turn = false;
        if self.lives() {
            self.run_stopping = true;
            // A stop over a clear or a close leaves what is waited for as it is; in settling it leaves the time alone.
            if self.awaited.is_none() {
                self.awaited = Some(Wait::Stop);
            }
            if self.phase != Phase::Settling {
                self.deadline = Some((DeadlineKind::Stop, e.until));
            }
        } else if !self.unsettled {
            self.phase = Phase::Resting;
            self.run.clear();
            self.deadline = None;
        }
    }

    fn fold_asked(&mut self, wait: Wait, until: Option<Timestamp>) {
        // A run that could not be settled is waited for, too: its end is the clear or the close.
        if self.lives() || self.unsettled {
            self.awaited = Some(wait);
            if let Some(until) = until.filter(|_| self.phase != Phase::Settling && self.lives()) {
                self.deadline = Some((DeadlineKind::Stop, until));
            }
        } else {
            // A start that is being made, a planned wait or a rest: nothing lives, the start is void.
            self.phase = Phase::Resting;
            self.run.clear();
            self.planned = None;
            self.deadline = None;
        }
    }

    fn fold_run_ended(&mut self, e: &RunEnded) {
        self.owed.retain(|o| !e.settled.contains(&o.message.id));
        for o in &mut self.owed {
            o.given_before |= e.owed_again.contains(&o.message.id);
        }
        self.cut_turn = e.turn_cut;
        self.streak = match (&self.streak, counts(e.cause)) {
            (_, false) => None,
            (Some(s), true) if s.cause == e.cause && !e.turn_completed => Some(Streak {
                cause: s.cause,
                count: s.count + 1,
                since: s.since,
            }),
            _ => Some(Streak {
                cause: e.cause,
                count: 1,
                since: e.when,
            }),
        };
        // Each of the two that start again at once is counted for itself, and counts to three.
        if e.cause == Cause::Server {
            self.server_differs += 1;
        } else if e.cause != Cause::Upgrade {
            self.server_differs = 0;
        }
        if e.cause == Cause::Upgrade {
            self.upgrades += 1;
        } else if e.cause != Cause::Server {
            self.upgrades = 0;
        }
        self.run.clear();
        self.run_stopping = false;
        self.awaited = None;
        self.deadline = None;
        self.lost_count = 0;
        self.unsettled = false;
        if e.plans {
            self.phase = Phase::Waiting;
            self.planned = Some(e.next_try);
        } else {
            self.phase = Phase::Resting;
            self.planned = None;
        }
    }

    // ---- what the state answers

    fn lives(&self) -> bool {
        !self.run.is_empty()
            && matches!(
                self.phase,
                Phase::Starting | Phase::Running | Phase::Ending | Phase::Settling
            )
    }

    fn kind(&self) -> Option<Kind> {
        self.opening.as_ref().map(|o| o.kind)
    }

    fn present_run(&self) -> String {
        if self.lives() {
            self.run.clone()
        } else {
            String::new()
        }
    }

    /// Whether the run that lives is ending: it is being ended, or a stop, a clear or a close waits for it.
    fn run_ends(&self) -> bool {
        matches!(self.phase, Phase::Ending | Phase::Settling)
            || self.run_stopping
            || self.awaited.is_some()
    }

    /// The run that is to have a message now: from StartMade on, and not while the run ends.
    fn run_for_message(&self) -> String {
        if matches!(self.phase, Phase::Starting | Phase::Running) && !self.run_ends() {
            self.run.clone()
        } else {
            String::new()
        }
    }

    fn waits(&self) -> Waits {
        self.waits.clone().unwrap_or(Waits {
            start: DEFAULT_START,
            stop: DEFAULT_STOP,
            settle: DEFAULT_SETTLE,
            first_retry: DEFAULT_FIRST_RETRY,
            longest_retry: DEFAULT_LONGEST_RETRY,
            give_up_after: DEFAULT_GIVE_UP_AFTER,
            ask: 0,
        })
    }

    fn name(&self) -> String {
        self.opening
            .as_ref()
            .map(|o| o.name.clone())
            .unwrap_or_default()
    }

    /// Whether the session is over, for the door.
    #[cfg(test)]
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Whether a run is being made, started or lived: a second start is refused (`InUse`) while this holds, and a person who asks for one
    /// is told so by the door.
    pub fn in_use(&self) -> bool {
        let busy = matches!(self.phase, Phase::Making | Phase::Starting | Phase::Running);
        busy && !(self.lives() && self.run_ends())
    }

    /// Whether the run before is being ended: a start that is asked meanwhile waits for it, and a person is told so.
    pub fn run_is_ending(&self) -> bool {
        self.lives() && self.run_ends()
    }

    /// The ids of the messages that are owed.
    #[cfg(test)]
    pub fn owed(&self) -> Vec<String> {
        self.owed.iter().map(|o| o.message.id.clone()).collect()
    }

    /// The present run, or none.
    #[cfg(test)]
    pub fn run(&self) -> &str {
        &self.run
    }

    /// What the session is doing, in the words of the diagram.
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Resting => "resting",
            Phase::Making => "making",
            Phase::Starting => "starting",
            Phase::Running => "running",
            Phase::Ending => "ending",
            Phase::Settling => "settling",
            Phase::Waiting => "waiting",
        }
    }

    /// Whether it sleeps.
    #[cfg(test)]
    pub fn sleeps(&self) -> bool {
        self.sleeps
    }

    /// The ends in a row, with the cause: none when there are none.
    #[cfg(test)]
    pub fn ends_in_a_row(&self) -> u32 {
        self.streak.as_ref().map_or(0, |s| s.count)
    }

    /// When the next try is planned, if one is.
    #[cfg(test)]
    pub fn planned(&self) -> Option<Timestamp> {
        self.planned
    }

    /// The title, or none.
    #[cfg(test)]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether a title is wanted.
    #[cfg(test)]
    pub fn title_wanted(&self) -> bool {
        self.title_wanted
    }

    fn start_wanted(
        &self,
        why: StartWhy,
        now: Timestamp,
        yes: bool,
        may_miss: bool,
    ) -> StartWanted {
        StartWanted {
            run: format!("{}.{}", self.name(), self.runs_made + 1),
            why,
            opening: self.opening.clone().unwrap_or_else(empty_opening),
            setup: self.setup.clone(),
            yes,
            may_miss,
            conversation: self.conversation.clone(),
            resumes_cut_turn: self.cut_turn && !self.run_stopping,
            until: plus(now, self.time_to_make()),
            again: false,
        }
    }

    /// The time for a start to be MADE (the library read, the runner begun). The start that the last start made brought is the time for
    /// the program to have started, which a program at a person's terminal has none of (0): its making has the default all the same, or
    /// its alarm fires at once and races the maker.
    fn time_to_make(&self) -> u32 {
        match self.waits().start {
            0 => DEFAULT_START,
            wait => wait,
        }
    }

    fn never_handed(&self) -> Vec<Message> {
        self.owed
            .iter()
            .filter(|o| !o.given_before)
            .map(|o| o.message.clone())
            .collect()
    }

    fn session_ended(&self, how: EndHow, run_goes_on: &str) -> SessionEnded {
        SessionEnded {
            how,
            session: self.name(),
            never_handed: self.never_handed(),
            run_goes_on: run_goes_on.to_owned(),
        }
    }

    // ---- commands

    /// OpenSession.
    pub fn open(
        &self,
        cmd: &OpenSession,
        now: Timestamp,
    ) -> Result<Vec<SessionEvent>, SessionIsOver> {
        if self.over {
            return Err(SessionIsOver {});
        }
        let sleeps = cmd.opens_as == OpensAs::Sleeping;
        let mut tx = Tx::new(self);
        if !self.opened {
            tx.push(SessionOpened {
                opening: cmd.opening.clone(),
                setup: cmd.setup.clone(),
                yes: cmd.yes,
                may_miss: cmd.may_miss,
                sleeps,
                run_goes_on: cmd.run_goes_on.clone(),
            });
            if !cmd.title.is_empty() {
                tx.push(TitleSet {
                    title: cmd.title.clone(),
                    by: TitleBy::Person,
                });
            }
        }
        for m in &cmd.messages {
            if !tx.state.owed.iter().any(|o| o.message.id == m.id) {
                let run = tx.state.run_for_message();
                tx.push(MessageTaken {
                    message: m.clone(),
                    run,
                });
            }
        }
        if sleeps && tx.state.lives() {
            let run = tx.state.run.clone();
            tx.push(StopAsked {
                run,
                until: cmd.until,
            });
        } else if !self.opened
            && !sleeps
            && tx.state.run.is_empty()
            && (cmd.opening.kind != Kind::Own || cmd.opens_as == OpensAs::AtOnce)
        {
            let wanted = match cmd.opens_as {
                OpensAs::AtOnce => true,
                OpensAs::WithMessage => !cmd.messages.is_empty(),
                _ => false,
            };
            if wanted {
                let wanted = tx
                    .state
                    .start_wanted(StartWhy::First, now, cmd.yes, cmd.may_miss);
                tx.push(wanted);
            }
        }
        Ok(tx.done())
    }

    /// TakeMessage.
    pub fn take(
        &self,
        cmd: &TakeMessage,
        now: Timestamp,
    ) -> Result<Vec<SessionEvent>, TakeMessageRefuses> {
        if self.over || !self.opened {
            return Err(SessionIsOver {}.into());
        }
        if self.owed.iter().any(|o| o.message.id == cmd.message.id) {
            return Ok(Vec::new());
        }
        if self.owed.len() >= MAX_OWED {
            return Err(TooMuchWaiting {}.into());
        }
        let mut tx = Tx::new(self);
        let run = self.run_for_message();
        tx.push(MessageTaken {
            message: cmd.message.clone(),
            run,
        });
        let s = &tx.state;
        if s.model_for_titles && !s.program_titles && s.title.is_empty() && !s.title_wanted {
            let beginning = s.first_words.clone();
            tx.push(TitleWanted { beginning });
        }
        let s = &tx.state;
        let wakes = !s.sleeps && s.kind() != Some(Kind::Own);
        if wakes && s.phase == Phase::Resting {
            if s.unsettled {
                let until = plus(now, s.waits().settle);
                let run = s.run.clone();
                tx.push(RunnerLost {
                    run,
                    until,
                    again: false,
                });
            } else if s.run.is_empty() {
                let wanted = s.start_wanted(StartWhy::Message, now, s.yes, s.may_miss);
                tx.push(wanted);
            }
        }
        Ok(tx.done())
    }

    /// StartSession.
    pub fn start(
        &self,
        cmd: &StartSession,
        now: Timestamp,
    ) -> Result<Vec<SessionEvent>, StartSessionRefuses> {
        if self.over || !self.opened {
            return Err(SessionIsOver {}.into());
        }
        let busy = matches!(self.phase, Phase::Making | Phase::Starting | Phase::Running);
        if busy && !(self.lives() && self.run_ends()) {
            return Err(InUse {}.into());
        }
        // A record that is set aside lets a worker go on by itself; one that the person types into has no command to run in until she
        // resumes it.
        if cmd.why == StartWhy::StoreAside && self.kind() == Some(Kind::Own) {
            return Ok(Vec::new());
        }
        let yes = cmd.yes || self.yes;
        let may_miss = cmd.may_miss || self.may_miss;
        let mut tx = Tx::new(self);
        match self.phase {
            _ if self.lives() && self.run_ends() => {
                tx.push(StartAwaited {
                    why: cmd.why,
                    yes,
                    may_miss,
                });
            }
            Phase::Resting if self.unsettled => {
                tx.push(StartAwaited {
                    why: cmd.why,
                    yes,
                    may_miss,
                });
                let until = plus(now, self.waits().settle);
                tx.push(RunnerLost {
                    run: self.run.clone(),
                    until,
                    again: false,
                });
            }
            _ => {
                let wanted = self.start_wanted(cmd.why, now, yes, may_miss);
                tx.push(wanted);
            }
        }
        Ok(tx.done())
    }

    /// StopSession.
    pub fn stop(&self, cmd: &StopSession) -> Result<Vec<SessionEvent>, SessionIsOver> {
        if self.over || !self.opened {
            return Err(SessionIsOver {});
        }
        Ok(vec![StopAsked {
            run: self.present_run(),
            until: cmd.until,
        }
        .into()])
    }

    /// ClearSession.
    pub fn clear(&self, now: Timestamp) -> Result<Vec<SessionEvent>, SessionIsOver> {
        if self.over || !self.opened {
            return Err(SessionIsOver {});
        }
        let mut tx = Tx::new(self);
        let run = self.present_run();
        tx.push(ClearAsked { run: run.clone() });
        self.after_ask(&mut tx, EndHow::Cleared, now);
        Ok(tx.done())
    }

    /// EndSession.
    pub fn end(
        &self,
        cmd: &EndSession,
        now: Timestamp,
    ) -> Result<Vec<SessionEvent>, SessionIsOver> {
        if self.over || !self.opened {
            return Err(SessionIsOver {});
        }
        let mut tx = Tx::new(self);
        tx.push(EndAsked {
            run: self.present_run(),
            until: cmd.until,
        });
        self.after_ask(&mut tx, EndHow::Closed, now);
        Ok(tx.done())
    }

    /// What follows a clear or a close: with no run it ends at once; with one that could not be settled, that is tried again.
    fn after_ask(&self, tx: &mut Tx, how: EndHow, now: Timestamp) {
        if self.unsettled {
            let until = plus(now, self.waits().settle);
            tx.push(RunnerLost {
                run: self.run.clone(),
                until,
                again: false,
            });
        }
        if !self.lives() && !self.unsettled {
            let ended = self.session_ended(how, "");
            tx.push(ended);
        }
    }

    /// Retitle.
    pub fn retitle(&self, cmd: &Retitle) -> Result<Vec<SessionEvent>, RetitleRefuses> {
        if self.over {
            return Err(SessionIsOver {}.into());
        }
        if !cmd.title.is_empty() {
            return Ok(vec![TitleSet {
                title: cmd.title.clone(),
                by: TitleBy::Person,
            }
            .into()]);
        }
        if !cmd.model_set {
            return Err(NoModelForTitles {}.into());
        }
        Ok(vec![TitleWanted {
            beginning: self.first_words.clone(),
        }
        .into()])
    }

    // ---- facts

    fn is_present(&self, run: &str) -> bool {
        !self.over && !self.run.is_empty() && self.run == run
    }

    /// RecordStartMade.
    pub fn start_made(&self, fact: &RecordStartMade, now: Timestamp) -> Vec<SessionEvent> {
        if self.over || self.phase != Phase::Making || self.run != fact.run {
            return Vec::new();
        }
        let mut launch: Launch = fact.launch.clone();
        launch.run = fact.run.clone();
        launch.why = self.making_why.unwrap_or(StartWhy::First);
        launch.conversation = self.making_conversation.clone();
        launch.owed = self.owed.iter().map(|o| o.message.clone()).collect();
        launch.given_before = self
            .owed
            .iter()
            .filter(|o| o.given_before)
            .map(|o| o.message.id.clone())
            .collect();
        launch.opening = self.opening.clone().unwrap_or_else(empty_opening);
        launch.titled = !self.title.is_empty();
        launch.resumes_cut_turn = self.cut_turn && !self.run_stopping;
        // A start with no time (a program at a person's terminal) has no moment: its way out is the runner's lock and connection.
        let until = if launch.waits.start == 0 {
            Timestamp::UNIX_EPOCH
        } else {
            plus(now, launch.waits.start)
        };
        let mut tx = Tx::new(self);
        tx.push(StartMade {
            launch,
            until,
            again: false,
        });
        let s = &tx.state;
        if s.model_for_titles
            && !s.program_titles
            && s.title.is_empty()
            && !s.title_wanted
            && !s.first_words.is_empty()
        {
            let beginning = s.first_words.clone();
            tx.push(TitleWanted { beginning });
        }
        tx.done()
    }

    /// RecordStartRefused.
    pub fn start_refused(&self, fact: &RecordStartRefused) -> Vec<SessionEvent> {
        if self.over || self.phase != Phase::Making || self.run != fact.run {
            return Vec::new();
        }
        let one_off = self.kind() == Some(Kind::OneOff);
        let mut tx = Tx::new(self);
        tx.push(StartRefused {
            run: fact.run.clone(),
            why: fact.why,
            detail: fact.detail.clone(),
            yes_would_allow: fact.yes_would_allow,
        });
        if one_off {
            let ended = tx.state.session_ended(EndHow::OneOffDone, "");
            tx.push(ended);
        }
        tx.done()
    }

    /// RecordRunTakenOver.
    pub fn run_taken_over(&self, fact: &RecordRunTakenOver) -> Vec<SessionEvent> {
        // A repeat, or the take-over of a run that a later one has followed: that one is not the present run again.
        if self.over
            || (self.run == fact.run && self.conversation == fact.conversation)
            || run_number(&fact.run) < self.runs_made
        {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        if !self.opened {
            tx.push(SessionOpened {
                opening: fact.opening.clone(),
                setup: fact.setup.clone(),
                yes: false,
                may_miss: false,
                sleeps: false,
                run_goes_on: fact.run.clone(),
            });
        }
        let owed = tx.state.owed.iter().map(|o| o.message.clone()).collect();
        tx.push(RunTakenOver {
            run: fact.run.clone(),
            conversation: fact.conversation.clone(),
            opening: tx.state.opening.clone().unwrap_or_else(empty_opening),
            guidance: fact.guidance.clone(),
            owed,
        });
        tx.done()
    }

    /// RecordMessagesSettled.
    pub fn messages_settled(&self, fact: &RecordMessagesSettled) -> Vec<SessionEvent> {
        if !self.is_present(&fact.run) {
            return Vec::new();
        }
        let ids: Vec<String> = fact
            .ids
            .iter()
            .filter(|id| self.owed.iter().any(|o| &o.message.id == *id))
            .cloned()
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        vec![MessagesSettled { ids }.into()]
    }

    /// RecordRunStarted: also for a run that was lost meanwhile, where only the id counts.
    pub fn run_started(&self, fact: &RecordRunStarted) -> Vec<SessionEvent> {
        let counts = self.is_present(&fact.run)
            && matches!(
                self.phase,
                Phase::Starting | Phase::Running | Phase::Ending | Phase::Settling
            )
            && !(self.conversation == fact.conversation && self.phase != Phase::Starting);
        if !counts {
            return Vec::new();
        }
        vec![RunStarted {
            run: fact.run.clone(),
            conversation: fact.conversation.clone(),
        }
        .into()]
    }

    /// RecordNotSettled.
    pub fn not_settled(&self, fact: &RecordNotSettled) -> Vec<SessionEvent> {
        if !self.is_present(&fact.run) || self.phase != Phase::Settling {
            return Vec::new();
        }
        vec![SessionGivenUp {
            run: fact.run.clone(),
            since: Timestamp::UNIX_EPOCH,
            tries: 0,
            cause: Cause::Crash,
            why: GiveUpWhy::OldAgentRuns,
            r#where: fact.r#where.clone(),
        }
        .into()]
    }

    /// RecordRunnerGone: the third time for one run is given up.
    pub fn runner_gone(&self, fact: &RecordRunnerGone, now: Timestamp) -> Vec<SessionEvent> {
        let looked = matches!(
            self.phase,
            Phase::Starting | Phase::Running | Phase::Ending | Phase::Settling
        );
        if !self.is_present(&fact.run) || !looked {
            return Vec::new();
        }
        if self.lost_count + 1 >= LOST_TRIES {
            return vec![SessionGivenUp {
                run: fact.run.clone(),
                since: Timestamp::UNIX_EPOCH,
                tries: self.lost_count,
                cause: Cause::Crash,
                why: GiveUpWhy::RunnerKeptVanishing,
                r#where: String::new(),
            }
            .into()];
        }
        let until = plus(now, self.waits().settle);
        vec![RunnerLost {
            run: fact.run.clone(),
            until,
            again: false,
        }
        .into()]
    }

    /// RecordTitle: a title that a person set wins over the program's and ctxloom's.
    pub fn title_fact(&self, fact: &RecordTitle) -> Vec<SessionEvent> {
        if self.over
            || fact.title.is_empty()
            || (self.title_by_hand && fact.by != TitleBy::Person)
            || self.title == fact.title
        {
            return Vec::new();
        }
        vec![TitleSet {
            title: fact.title.clone(),
            by: fact.by,
        }
        .into()]
    }

    /// RecordFirstWords.
    pub fn first_words(&self, fact: &RecordFirstWords) -> Vec<SessionEvent> {
        let asks = self.model_for_titles && !self.program_titles;
        if !self.is_present(&fact.run) || !asks || !self.title.is_empty() || self.title_wanted {
            return Vec::new();
        }
        vec![TitleWanted {
            beginning: fact.beginning.clone(),
        }
        .into()]
    }

    /// RecordModelChosen.
    pub fn model_chosen(&self, fact: &RecordModelChosen) -> Vec<SessionEvent> {
        let same = self.setup.model == fact.model
            && (fact.effort.is_empty() || self.setup.effort == fact.effort);
        if !self.is_present(&fact.run) || fact.model.is_empty() || same {
            return Vec::new();
        }
        vec![ModelChosen {
            model: fact.model.clone(),
            effort: fact.effort.clone(),
            run: fact.run.clone(),
        }
        .into()]
    }

    /// RecordTitleCalled: the model is asked once for a try.
    pub fn title_called(&self, fact: &RecordTitleCalled) -> Vec<SessionEvent> {
        if self.over || !self.title_wanted || self.title_called.is_some() {
            return Vec::new();
        }
        vec![TitleCalled { until: fact.until }.into()]
    }

    /// RecordTitleFailed.
    pub fn title_failed(&self, fact: &RecordTitleFailed) -> Vec<SessionEvent> {
        if self.over || !self.title_wanted {
            return Vec::new();
        }
        vec![TitleFailed {
            why: fact.why.clone(),
            // The page: at most the time that is set, and once more after a limit. `[inferred]`: the session counts the tries.
            never: fact.never || self.title_tries >= MAX_TITLE_TRIES,
            again: fact.again,
        }
        .into()]
    }

    /// The alarms `runner`, `restart` and `title`: each says only that a time came, and the state says whether it still counts.
    pub fn alarm(&self, id: &str, at: Timestamp, now: Timestamp) -> Vec<SessionEvent> {
        if self.over {
            return Vec::new();
        }
        match id {
            "runner" => self.alarm_runner(at, now),
            "restart" => self.alarm_restart(at, now),
            "title" => self.alarm_title(at),
            _ => Vec::new(),
        }
    }

    /// Whether the alarm came so long after its moment that nobody could hear meanwhile: the daemon was away, or the computer slept.
    fn overdue(at: Timestamp, now: Timestamp) -> bool {
        now > plus(at, LATE_BY)
    }

    fn alarm_runner(&self, at: Timestamp, now: Timestamp) -> Vec<SessionEvent> {
        let Some((kind, due)) = self.deadline else {
            return Vec::new();
        };
        if due != at {
            return Vec::new();
        }
        // A start that is made or not reported, and a run that is settled, begin their time anew when the alarm is overdue: the report
        // may lie in the runner's store, on its way. A stop, a close, a clear that waits and the rest do not: they would only take longer
        // `[inferred]` (the page names a stop, a close and a finished child; a clear is its row to add).
        if Self::overdue(at, now) && self.awaited.is_none() {
            match (kind, self.phase) {
                (DeadlineKind::Making, Phase::Making) => {
                    return vec![
                        StartWanted::once_more(&self.run, plus(now, self.time_to_make())).into(),
                    ];
                }
                (DeadlineKind::Start, Phase::Starting) => {
                    return vec![
                        StartMade::once_more(&self.run, plus(now, self.waits().start)).into(),
                    ];
                }
                (DeadlineKind::Settle, Phase::Settling) => {
                    return vec![RunnerLost {
                        run: self.run.clone(),
                        until: plus(now, self.waits().settle),
                        again: true,
                    }
                    .into()];
                }
                _ => {}
            }
        }
        let ends = |why| {
            vec![RunnerEndWanted {
                run: self.run.clone(),
                why,
            }
            .into()]
        };
        match (kind, self.phase) {
            (DeadlineKind::Making, Phase::Making) => {
                let one_off = self.kind() == Some(Kind::OneOff);
                let mut tx = Tx::new(self);
                tx.push(StartRefused {
                    run: self.run.clone(),
                    why: RefusedWhy::StartNotMade,
                    detail: String::new(),
                    yes_would_allow: false,
                });
                if one_off {
                    let ended = tx.state.session_ended(EndHow::OneOffDone, "");
                    tx.push(ended);
                }
                tx.done()
            }
            (DeadlineKind::Start, Phase::Starting) => ends(RunnerEndWhy::DidNotStart),
            (DeadlineKind::Stop, Phase::Starting | Phase::Running) => {
                ends(RunnerEndWhy::DidNotStop)
            }
            (DeadlineKind::Settle, Phase::Settling) => ends(RunnerEndWhy::DoesNotSettle),
            _ => Vec::new(),
        }
    }

    fn alarm_restart(&self, at: Timestamp, now: Timestamp) -> Vec<SessionEvent> {
        if self.phase != Phase::Waiting || self.planned != Some(at) || self.sleeps {
            return Vec::new();
        }
        let why = if self
            .streak
            .as_ref()
            .is_some_and(|s| s.cause == Cause::Limit)
        {
            StartWhy::Limit
        } else {
            StartWhy::Restart
        };
        vec![self.start_wanted(why, now, self.yes, self.may_miss).into()]
    }

    fn alarm_title(&self, at: Timestamp) -> Vec<SessionEvent> {
        if !self.title_wanted {
            return Vec::new();
        }
        // The model gave no answer in time: that try fails, for good `[inferred]`.
        if self.title_called == Some(at) {
            return vec![TitleFailed {
                why: "no answer in time".to_owned(),
                never: true,
                again: Timestamp::UNIX_EPOCH,
            }
            .into()];
        }
        if self.title_again != Some(at) {
            return Vec::new();
        }
        vec![TitleWanted {
            beginning: self.first_words.clone(),
        }
        .into()]
    }

    /// RecordRunEnded: what the end of a run leads to, the first that fits.
    pub fn run_ended(&self, fact: &RecordRunEnded, now: Timestamp) -> Vec<SessionEvent> {
        if self.over || self.run.is_empty() || self.run != fact.run {
            return Vec::new();
        }
        let on_purpose = fact.cut_on_purpose || self.run_stopping;
        let cause = self.judge(fact);
        let owed = |ids: &[String]| {
            ids.iter()
                .filter(|id| self.owed.iter().any(|o| &o.message.id == *id))
                .cloned()
                .collect::<Vec<_>>()
        };
        let after_stop = |id: &String| {
            self.owed
                .iter()
                .any(|o| &o.message.id == id && o.after_stop)
        };
        let (settled, owed_again): (Vec<String>, Vec<String>) = if on_purpose {
            owed(&fact.unanswered)
                .into_iter()
                .partition(|id| !after_stop(id))
        } else {
            (Vec::new(), owed(&fact.unanswered))
        };
        let turn_cut = !on_purpose && (fact.turn_cut || (self.cut_turn && !fact.turn_completed));
        let mut ended = RunEnded {
            run: fact.run.clone(),
            how: fact.how,
            code: fact.code,
            signal: fact.signal,
            cause,
            when: fact.when,
            turn_cut,
            plans: false,
            next_try: Timestamp::UNIX_EPOCH,
            settled,
            owed_again,
            store_damaged: fact.store_damaged,
            unreadable: fact.unreadable.clone(),
            problem: fact.problem.clone(),
            turn_completed: fact.turn_completed,
        };
        // The streak that this end makes, to know the wait and whether to give up.
        let mut probe = self.clone();
        probe.fold(&ended.clone().into());
        let next = self.next_after(&probe, &ended, fact);
        if let Next::Plan(at) = next {
            ended.plans = true;
            ended.next_try = at;
        }
        let mut tx = Tx::new(self);
        tx.push(ended);
        match next {
            Next::End(how) => {
                let e = tx.state.session_ended(how, &fact.goes_on_as);
                tx.push(e);
            }
            Next::Start(why, yes, may_miss) => {
                let w = tx.state.start_wanted(why, now, yes, may_miss);
                tx.push(w);
            }
            Next::GiveUp => {
                let s = tx.state.streak.clone();
                tx.push(SessionGivenUp {
                    run: fact.run.clone(),
                    since: s.as_ref().map_or(fact.when, |s| s.since),
                    tries: s.as_ref().map_or(0, |s| s.count),
                    cause: s.map_or(cause, |s| s.cause),
                    why: GiveUpWhy::KeptCrashing,
                    r#where: String::new(),
                });
            }
            Next::Refuse => {
                tx.push(StartRefused {
                    run: fact.run.clone(),
                    why: if cause == Cause::Upgrade {
                        RefusedWhy::NewVersion
                    } else {
                        RefusedWhy::ServersDiffer
                    },
                    detail: fact.differs.join(", "),
                    yes_would_allow: false,
                });
            }
            Next::Plan(_) | Next::Rest => {}
        }
        tx.done()
    }

    /// The cause of an end as the session judges it: what the session itself knows counts more than what a killed run could say.
    fn judge(&self, fact: &RecordRunEnded) -> Cause {
        match (self.awaited, fact.how) {
            (Some(Wait::Clear), _) | (_, Ending::Cleared) => return Cause::Cleared,
            (Some(Wait::End), _) | (_, Ending::Closed) => return Cause::Closed,
            _ => {}
        }
        if self.run_stopping || fact.how == Ending::Stopped {
            return Cause::Stopped;
        }
        match fact.how {
            Ending::Limit => Cause::Limit,
            Ending::Upgrade => Cause::Upgrade,
            Ending::ServerDiffers => Cause::Server,
            Ending::AskUnanswered => Cause::AskUnanswered,
            _ => Cause::Crash,
        }
    }

    fn next_after(&self, probe: &DefaultSession, ended: &RunEnded, fact: &RecordRunEnded) -> Next {
        let own = self.kind() == Some(Kind::Own);
        match ended.cause {
            Cause::Cleared => return Next::End(EndHow::Cleared),
            Cause::Closed => return Next::End(EndHow::Closed),
            _ => {}
        }
        if self.kind() == Some(Kind::OneOff) {
            return Next::End(EndHow::OneOffDone);
        }
        if fact.store_damaged {
            return Next::Rest;
        }
        if let Some((why, yes, may_miss)) = self.start_awaited {
            return Next::Start(why, yes, may_miss);
        }
        if probe.sleeps || own {
            return Next::Rest;
        }
        let wakes = !self.owed.is_empty();
        match ended.cause {
            Cause::Stopped if wakes => {
                return Next::Start(StartWhy::Message, self.yes, self.may_miss)
            }
            Cause::Upgrade if probe.upgrades <= SERVER_TRIES => {
                return Next::Start(StartWhy::Upgrade, self.yes, self.may_miss)
            }
            Cause::Server if probe.server_differs <= SERVER_TRIES => {
                return Next::Start(StartWhy::Server, self.yes, self.may_miss)
            }
            Cause::Upgrade | Cause::Server => return Next::Refuse,
            // A limit that names no time takes the growing wait below.
            Cause::Limit if fact.limit_until > fact.when => return Next::Plan(fact.limit_until),
            _ => {}
        }
        if ended.cause == Cause::Stopped
            || !(wakes || ended.turn_cut || ended.cause == Cause::Limit)
        {
            return Next::Rest;
        }
        let waits = self.waits();
        let (count, since) = probe
            .streak
            .as_ref()
            .map_or((1, fact.when), |s| (s.count, s.since));
        let wait = u64::from(waits.first_retry)
            .saturating_mul(1u64 << (count - 1).min(30))
            .min(u64::from(waits.longest_retry));
        let at = fact
            .when
            .checked_add(Duration::from_secs(wait))
            .unwrap_or(Timestamp::MAX);
        let limit = plus(since, waits.give_up_after);
        if at >= limit {
            Next::GiveUp
        } else {
            Next::Plan(at)
        }
    }
}

enum Next {
    Rest,
    End(EndHow),
    Start(StartWhy, bool, bool),
    Plan(Timestamp),
    GiveUp,
    Refuse,
}

fn beginning(text: &str) -> String {
    text.chars().take(200).collect()
}

fn empty_opening() -> Opening {
    Opening {
        name: String::new(),
        worker: String::new(),
        kind: Kind::Child,
        role: String::new(),
        orchestrator: String::new(),
        orchestrator_in_container: false,
        project: String::new(),
        directory: String::new(),
        own_directory: false,
        branch: String::new(),
    }
}

impl Session for DefaultSession {
    fn open_session(
        &self,
        c: &OpenSession,
        ctx: &Context,
    ) -> Result<OpenSessionEmits<Self>, Failed<SessionIsOver>> {
        self.open(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    SessionEvent,
                    OpenSessionEmits,
                    SessionOpened,
                    TitleSet,
                    MessageTaken,
                    StopAsked,
                    StartWanted
                )(events)
                .map_err(Failed::from)
            })
    }
    fn take_message(
        &self,
        c: &TakeMessage,
        ctx: &Context,
    ) -> Result<TakeMessageEmits<Self>, Failed<TakeMessageRefuses>> {
        self.take(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    SessionEvent,
                    TakeMessageEmits,
                    MessageTaken,
                    TitleWanted,
                    StartWanted,
                    RunnerLost
                )(events)
                .map_err(Failed::from)
            })
    }
    fn start_session(
        &self,
        c: &StartSession,
        ctx: &Context,
    ) -> Result<StartSessionEmits<Self>, Failed<StartSessionRefuses>> {
        self.start(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    SessionEvent,
                    StartSessionEmits,
                    StartWanted,
                    StartAwaited,
                    RunnerLost
                )(events)
                .map_err(Failed::from)
            })
    }
    fn stop_session(
        &self,
        c: &StopSession,
        _: &Context,
    ) -> Result<StopSessionEmits<Self>, Failed<SessionIsOver>> {
        self.stop(c).map_err(Failed::from).and_then(|events| {
            emits!(SessionEvent, StopSessionEmits, StopAsked)(events).map_err(Failed::from)
        })
    }
    fn clear_session(
        &self,
        _: &ClearSession,
        ctx: &Context,
    ) -> Result<ClearSessionEmits<Self>, Failed<SessionIsOver>> {
        self.clear(ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    SessionEvent,
                    ClearSessionEmits,
                    ClearAsked,
                    SessionEnded,
                    RunnerLost
                )(events)
                .map_err(Failed::from)
            })
    }
    fn end_session(
        &self,
        c: &EndSession,
        ctx: &Context,
    ) -> Result<EndSessionEmits<Self>, Failed<SessionIsOver>> {
        self.end(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    SessionEvent,
                    EndSessionEmits,
                    EndAsked,
                    SessionEnded,
                    RunnerLost
                )(events)
                .map_err(Failed::from)
            })
    }
    fn retitle(
        &self,
        c: &Retitle,
        _: &Context,
    ) -> Result<RetitleEmits<Self>, Failed<RetitleRefuses>> {
        DefaultSession::retitle(self, c)
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(SessionEvent, RetitleEmits, TitleSet, TitleWanted)(events)
                    .map_err(Failed::from)
            })
    }
    fn record_start_made(
        &self,
        f: &RecordStartMade,
        ctx: &Context,
    ) -> Result<RecordStartMadeEmits, Bug> {
        emits!(SessionEvent, RecordStartMadeEmits, StartMade, TitleWanted)(
            self.start_made(f, ctx.recorded_at()),
        )
    }
    fn record_start_refused(
        &self,
        f: &RecordStartRefused,
        _: &Context,
    ) -> Result<RecordStartRefusedEmits, Bug> {
        emits!(
            SessionEvent,
            RecordStartRefusedEmits,
            StartRefused,
            SessionEnded
        )(self.start_refused(f))
    }
    fn record_run_taken_over(
        &self,
        f: &RecordRunTakenOver,
        _: &Context,
    ) -> Result<RecordRunTakenOverEmits, Bug> {
        emits!(
            SessionEvent,
            RecordRunTakenOverEmits,
            SessionOpened,
            RunTakenOver
        )(self.run_taken_over(f))
    }
    fn record_messages_settled(
        &self,
        f: &RecordMessagesSettled,
        _: &Context,
    ) -> Result<RecordMessagesSettledEmits, Bug> {
        emits!(SessionEvent, RecordMessagesSettledEmits, MessagesSettled)(self.messages_settled(f))
    }
    fn record_run_started(
        &self,
        f: &RecordRunStarted,
        _: &Context,
    ) -> Result<RecordRunStartedEmits, Bug> {
        emits!(SessionEvent, RecordRunStartedEmits, RunStarted)(self.run_started(f))
    }
    fn record_run_ended(
        &self,
        f: &RecordRunEnded,
        ctx: &Context,
    ) -> Result<RecordRunEndedEmits, Bug> {
        emits!(
            SessionEvent,
            RecordRunEndedEmits,
            RunEnded,
            StartWanted,
            SessionGivenUp,
            StartRefused,
            SessionEnded
        )(self.run_ended(f, ctx.recorded_at()))
    }
    fn record_not_settled(
        &self,
        f: &RecordNotSettled,
        _: &Context,
    ) -> Result<RecordNotSettledEmits, Bug> {
        emits!(SessionEvent, RecordNotSettledEmits, SessionGivenUp)(self.not_settled(f))
    }
    fn record_runner_gone(
        &self,
        f: &RecordRunnerGone,
        ctx: &Context,
    ) -> Result<RecordRunnerGoneEmits, Bug> {
        emits!(
            SessionEvent,
            RecordRunnerGoneEmits,
            RunnerLost,
            SessionGivenUp
        )(self.runner_gone(f, ctx.recorded_at()))
    }
    fn record_title(&self, f: &RecordTitle, _: &Context) -> Result<RecordTitleEmits, Bug> {
        emits!(SessionEvent, RecordTitleEmits, TitleSet)(self.title_fact(f))
    }
    fn record_first_words(
        &self,
        f: &RecordFirstWords,
        _: &Context,
    ) -> Result<RecordFirstWordsEmits, Bug> {
        emits!(SessionEvent, RecordFirstWordsEmits, TitleWanted)(self.first_words(f))
    }
    fn record_model_chosen(
        &self,
        f: &RecordModelChosen,
        _: &Context,
    ) -> Result<RecordModelChosenEmits, Bug> {
        emits!(SessionEvent, RecordModelChosenEmits, ModelChosen)(self.model_chosen(f))
    }
    fn record_title_called(
        &self,
        f: &RecordTitleCalled,
        _: &Context,
    ) -> Result<RecordTitleCalledEmits, Bug> {
        emits!(SessionEvent, RecordTitleCalledEmits, TitleCalled)(self.title_called(f))
    }
    fn record_title_failed(
        &self,
        f: &RecordTitleFailed,
        _: &Context,
    ) -> Result<RecordTitleFailedEmits, Bug> {
        emits!(SessionEvent, RecordTitleFailedEmits, TitleFailed)(self.title_failed(f))
    }
    fn record_alarm(&self, f: &RecordAlarm, ctx: &Context) -> Result<SessionRecordAlarmEmits, Bug> {
        emits!(
            SessionEvent,
            SessionRecordAlarmEmits,
            RunnerEndWanted,
            StartRefused,
            SessionEnded,
            StartWanted,
            TitleWanted,
            TitleFailed,
            StartMade,
            RunnerLost
        )(self.alarm(&f.alarm_id, f.at, ctx.recorded_at()))
    }
    apply_by_fold!(
        apply_session_opened(SessionOpened),
        apply_message_taken(MessageTaken),
        apply_start_wanted(StartWanted),
        apply_start_awaited(StartAwaited),
        apply_start_made(StartMade),
        apply_start_refused(StartRefused),
        apply_run_taken_over(RunTakenOver),
        apply_run_started(RunStarted),
        apply_model_chosen(ModelChosen),
        apply_messages_settled(MessagesSettled),
        apply_stop_asked(StopAsked),
        apply_clear_asked(ClearAsked),
        apply_end_asked(EndAsked),
        apply_runner_end_wanted(RunnerEndWanted),
        apply_runner_lost(RunnerLost),
        apply_run_ended(RunEnded),
        apply_session_given_up(SessionGivenUp),
        apply_session_ended(SessionEnded),
        apply_title_wanted(TitleWanted),
        apply_title_called(TitleCalled),
        apply_title_set(TitleSet),
        apply_title_failed(TitleFailed),
    );
}

/// This crate's en-US messages, under the name that the codes of its refusals begin with.
pub const EN_US: (&str, &str) = (
    "ctxloom-next-session-v1",
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every refusal, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn angzarr_embedded::coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(SessionIsOver {}),
        Box::new(TooMuchWaiting {}),
        Box::new(InUse {}),
        Box::new(NoModelForTitles {}),
    ]
}

#[cfg(test)]
#[path = "default_session.test.rs"]
mod tests;

#[cfg(test)]
#[path = "flows.test.rs"]
mod flows;
