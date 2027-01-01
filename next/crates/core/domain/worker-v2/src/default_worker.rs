//! DefaultWorker: the state of one worker and what it decides, as `workers-design.md` says it. Every decision is a pure function of
//! the state, the input and the moment `now` (the time at which it is recorded, which the caller gives) and returns the events it
//! records; the fold is the one place where the state changes. No clock, no thread, no I/O.

use std::collections::BTreeSet;

use angzarr_embedded::Timestamp;
use words_v2::domain::{Kind, Message, Opening, RefusedWhy, Setup, Urgency};
use worker_rules::MESSAGE_LIMIT;

use crate::domain::*;
use words_v2::{apply_by_fold, emits, plus};

/// The name that a message has when a person sent it: what the lists and the agent read as `from` (`you`). The one name: the door of the
/// person sends it, and the worker knows by it who may wake a child.
pub const PERSON: &str = "you";
/// The name that a message has when ctxloom sent it.
pub const CTXLOOM: &str = "ctxloom";
/// How long after an alarm a close that does not end is tried again, in seconds. `[inferred]`
pub const CLOSE_RETRY: u64 = 30;

#[derive(Clone, Debug, PartialEq)]
struct Question {
    id: String,
    what: Asks,
    until: Timestamp,
    change: Option<Change>,
}

/// A message that is not done with, and whether it was passed to a run before.
#[derive(Clone, Debug, PartialEq)]
struct Owed {
    message: Message,
    passed_before: bool,
    /// It came after the latest stop or clear, which a run that the worker had not heard of may still be on its way to: the cut of that
    /// stop is not its.
    after_stop: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Closing {
    caller: Caller,
    waiting: Vec<String>,
    until: Timestamp,
    /// How often the close was found not to end, for the first time to be told.
    delays: u32,
}

/// One worker: what it holds in mind, as its page lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefaultWorker {
    opened: bool,
    closed: bool,
    name: String,
    kind: Option<Kind>,
    role: String,
    orchestrator: String,
    orchestrator_in_container: bool,
    project: String,
    title: String,
    directory: String,
    branch: String,
    own_directory: bool,
    making: bool,
    commit: String,
    missing_worktree: bool,
    store_damaged: bool,
    /// The run and the file that cannot be read, as StoreDamaged said.
    damaged: (String, String),
    host: Option<String>,
    stopped: Option<Timestamp>,
    halted: Option<HaltWhy>,
    setup: Setup,
    image: String,
    may_miss: bool,
    yes_host: bool,
    children: Vec<String>,
    writers: BTreeSet<String>,
    session: u32,
    awaited: bool,
    /// Every message that is not done with, whole, in the order of acceptance.
    owed: Vec<Owed>,
    /// How many messages this worker has accepted, each once: the place of the next.
    accepted: u64,
    /// The present run: the one that the worker heard of last and has neither stopped nor cleared, that has not refused a message, and
    /// since which the worker was not halted. None without one.
    run: String,
    /// The run that was passed on last, so that a run it knows is not passed to twice.
    passed_run: String,
    /// The run that this worker has stopped or cleared: what a killed runner that never heard of it reports as cut, was cut on purpose.
    stopped_run: String,
    /// A stop or a clear came and no run has been passed anything since.
    since_stop: bool,
    /// A run of the next session that was heard of before the present session's end: kept until that session is the present one.
    next_run: String,
    questions: Vec<Question>,
    closing: Option<Closing>,
    end_wanted: bool,
    /// A resume came while there was no session to start: the next one starts at once.
    start_at_once: bool,
}

/// Whether `file` lies inside `directory`, by its words: no way up (`..`) and the directory as its beginning.
fn inside(directory: &str, file: &str) -> bool {
    let path = std::path::Path::new(file);
    let up = path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir));
    !directory.is_empty() && !up && path.starts_with(directory)
}

words_v2::tx!(DefaultWorker, WorkerEvent);

impl Tx {
    /// Whoever may wake a worker has done so: its directory is made first if it is missing. The start of the session that follows is
    /// asked of the session by the policy, and the messages are passed on to the run that it makes.
    fn after_wake(&mut self) {
        let s = &self.state;
        if s.missing_worktree && !s.making {
            let wanted = WorktreeWanted {
                name: s.name.clone(),
                project: s.project.clone(),
                commit: s.commit.clone(),
            };
            self.push(wanted);
        }
    }

    /// A close that has all it waited for goes on: the session is asked to end, or the worker is closed.
    fn go_on_closing(&mut self, until: Timestamp) {
        let s = &self.state;
        let Some(closing) = &s.closing else { return };
        if !closing.waiting.is_empty() || s.making || s.end_wanted || s.closed {
            return;
        }
        if s.session > 0 {
            let session = s.session;
            self.push(SessionEndWanted {
                session,
                until,
                name: self.state.name.clone(),
            });
        } else {
            let closed = self.state.worker_closed();
            self.push(closed);
        }
    }
}

impl DefaultWorker {
    /// The worker's state after `events`, in order.
    pub fn folded(events: impl IntoIterator<Item = WorkerEvent>) -> Self {
        let mut w = Self::default();
        for event in events {
            w.fold(&event);
        }
        w
    }

    // ---- the fold

    /// Folds one event.
    pub fn fold(&mut self, event: &WorkerEvent) {
        match event {
            WorkerEvent::WorkerOpened(e) => self.fold_opened(e),
            WorkerEvent::WorktreeWanted(e) => {
                self.making = true;
                self.commit = e.commit.clone();
            }
            WorkerEvent::WorktreeMade(e) => {
                self.directory = e.directory.clone();
                self.branch = e.branch.clone();
                self.own_directory = true;
                self.making = false;
                self.missing_worktree = false;
            }
            WorkerEvent::WorktreeRefused(_) => {
                self.making = false;
                self.missing_worktree = true;
            }
            WorkerEvent::SessionWanted(e) => self.fold_session_wanted(e),
            WorkerEvent::MessageAccepted(e) => self.fold_accepted(e),
            WorkerEvent::MessagesPassedOn(e) => self.fold_passed_on(e),
            WorkerEvent::MessagesSettled(e) => self.owed.retain(|o| !e.ids.contains(&o.message.id)),
            WorkerEvent::MessagesLeft(e) => self.fold_left(e),
            WorkerEvent::EntryDismissed(_) => {}
            WorkerEvent::MessageSent(_) => {}
            WorkerEvent::WorkerStopped(e) => self.fold_stopped(e),
            WorkerEvent::WorkerResumed(e) => {
                self.stopped = None;
                self.halted = None;
                self.may_miss = e.may_miss;
                // No session to start yet: the one that comes starts at once.
                self.start_at_once = e.session == 0;
            }
            WorkerEvent::WorkerSetUp(e) => self.fold_set_up(e),
            WorkerEvent::WorkerHalted(e) => {
                self.run.clear();
                self.halted = Some(e.why);
                if e.why == HaltWhy::OldAgentRuns {
                    self.awaited = false;
                }
            }
            WorkerEvent::StoreDamaged(e) => {
                self.store_damaged = true;
                // A StoreDamaged that only says why the file could not be set aside keeps the file it had.
                if !e.unreadable.is_empty() {
                    self.damaged = (e.run.clone(), e.unreadable.clone());
                }
            }
            WorkerEvent::StoreAsideWanted(_) => {}
            WorkerEvent::StoreSetAside(_) => self.store_damaged = false,
            WorkerEvent::PersonAsked(e) => self.fold_asked(e),
            WorkerEvent::PersonAnswered(e) => self.fold_answered(e),
            WorkerEvent::ClearAsked(_) => {
                self.awaited = true;
                self.note_stop();
            }
            WorkerEvent::CloseAsked(e) => {
                self.closing = Some(Closing {
                    caller: e.caller.clone(),
                    waiting: e.children.clone(),
                    until: e.until,
                    delays: 0,
                });
            }
            WorkerEvent::CloseFailed(_) => self.closing = None,
            WorkerEvent::CloseDelayed(e) => {
                if let Some(c) = &mut self.closing {
                    c.until = e.until;
                    c.delays += 1;
                }
            }
            WorkerEvent::SessionEndWanted(e) => {
                self.end_wanted = true;
                if let Some(c) = &mut self.closing {
                    c.until = e.until;
                }
            }
            WorkerEvent::WorkerClosed(_) => self.closed = true,
            WorkerEvent::WorktreeEnded(e) => {
                if matches!(e.how, WorktreeHow::Removed | WorktreeHow::AlreadyGone) {
                    self.directory.clear();
                }
            }
            WorkerEvent::ChildWanted(e) => self.children.push(e.name.clone()),
            WorkerEvent::ChildNotOpened(e) => {
                self.children.retain(|c| c != &e.child);
                if let Some(c) = &mut self.closing {
                    c.waiting.retain(|w| w != &e.child);
                }
            }
            WorkerEvent::ChildClosed(e) => {
                self.children.retain(|c| c != &e.child);
                if let Some(c) = &mut self.closing {
                    c.waiting.retain(|w| w != &e.child);
                }
            }
        }
    }

    /// A new session has no run yet; one of it that was heard of before is the present one now.
    fn fold_session_wanted(&mut self, e: &SessionWanted) {
        self.session = e.number;
        self.awaited = false;
        self.start_at_once = false;
        self.run.clear();
        self.stopped_run.clear();
        self.since_stop = false;
        if session_number(&self.next_run) <= e.number {
            self.next_run.clear();
        }
    }

    fn fold_left(&mut self, e: &MessagesLeft) {
        if self.run == e.run {
            self.run.clear();
        }
    }

    /// A stop or a clear: what is owed now is what it concerns, and the run that is present is the one it stopped. A second one, with no
    /// run present, leaves the run that the first stopped.
    fn note_stop(&mut self) {
        if !self.run.is_empty() {
            self.stopped_run = std::mem::take(&mut self.run);
        }
        for o in &mut self.owed {
            o.after_stop = false;
        }
        self.since_stop = true;
    }

    /// The run that was stopped is remembered, so that what a killed runner reports of it, as cut, was cut on purpose.
    fn fold_stopped(&mut self, e: &WorkerStopped) {
        self.note_stop();
        self.stopped = Some(e.until);
        self.yes_host = false;
        self.may_miss = false;
        self.start_at_once = false;
        self.questions.retain(|q| self.host.as_ref() != Some(&q.id));
        self.host = None;
    }

    fn fold_asked(&mut self, e: &PersonAsked) {
        self.questions.push(Question {
            id: e.id.clone(),
            what: e.what,
            until: e.until,
            change: (e.what == Asks::Change).then(|| e.change.clone()),
        });
        if e.what == Asks::Host {
            self.host = Some(e.id.clone());
        }
    }

    fn fold_answered(&mut self, e: &PersonAnswered) {
        self.questions.retain(|q| q.id != e.id);
        if self.host.as_ref() == Some(&e.id) {
            self.host = None;
            self.yes_host = e.answer == "yes";
        }
    }

    fn fold_opened(&mut self, e: &WorkerOpened) {
        self.opened = true;
        self.name = e.name.clone();
        self.kind = Some(e.kind);
        self.role = e.role.clone();
        self.orchestrator = e.orchestrator.clone();
        self.orchestrator_in_container = e.orchestrator_in_container;
        self.project = e.project.clone();
        self.title = e.title.clone();
        self.directory = e.directory.clone();
        self.may_miss = e.may_miss;
    }

    fn fold_accepted(&mut self, e: &MessageAccepted) {
        self.accepted = self.accepted.max(e.message.place + 1);
        if e.message.from != CTXLOOM {
            self.writers.insert(e.message.from.clone());
        }
        if e.message.may_wake {
            self.stopped = None;
            self.halted = None;
        }
        if !self.owed.iter().any(|o| o.message.id == e.message.id) {
            self.owed.push(Owed {
                message: e.message.clone(),
                // One that goes to a run at once is passed to it: a later run has it as passed before.
                passed_before: !e.run.is_empty(),
                after_stop: self.since_stop,
            });
        }
    }

    fn fold_passed_on(&mut self, e: &MessagesPassedOn) {
        self.since_stop = false;
        self.run = e.run.clone();
        self.passed_run = e.run.clone();
        self.stopped_run.clear();
        for o in &mut self.owed {
            o.passed_before = true;
        }
    }

    fn fold_set_up(&mut self, e: &WorkerSetUp) {
        let s = &e.setup;
        if !s.program.is_empty() {
            self.setup = s.clone();
            self.image = e.image.clone();
        } else if !s.model.is_empty() {
            self.setup.model = s.model.clone();
            if !s.effort.is_empty() {
                self.setup.effort = s.effort.clone();
            }
        }
        self.halted = None;
        if session_number(&e.run) > self.session {
            self.next_run = e.run.clone();
        }
        let host = self.host.take();
        self.questions.retain(|q| host.as_ref() != Some(&q.id));
    }

    // ---- what the state answers

    fn is_own(&self) -> bool {
        self.kind == Some(Kind::Own)
    }

    /// Whether something keeps the worker from working: its worktree or store is missing, the person is asked about the host, or it
    /// waits (stopped, given up, refused). A message that wakes takes the last off.
    fn rests_after(&self, wakes: bool) -> bool {
        self.missing_worktree
            || self.store_damaged
            || self.host.is_some()
            || (!wakes && (self.stopped.is_some() || self.halted.is_some()))
    }

    /// Whether a start is wanted when the run refused: the worker does not rest and its session is started by messages.
    fn start_wanted_after_left(&self) -> bool {
        self.session_for_message() > 0
            && !self.is_own()
            && self.closing.is_none()
            && !self.rests_after(false)
    }

    /// The run that a message goes to now, or none.
    fn run_for_message(&self) -> String {
        if self.awaited {
            String::new()
        } else {
            self.run.clone()
        }
    }

    /// The session that is asked to start for a message: the present one, unless the next is awaited or there is none yet.
    fn session_for_message(&self) -> u32 {
        if self.awaited {
            0
        } else {
            self.session
        }
    }

    /// Whether a start is wanted for a message that is accepted: no run, nothing that rests the worker or waits for the next session,
    /// and a session that messages start (a person's own worker is started by a resume only).
    fn start_wanted(&self, wakes: bool) -> bool {
        self.run_for_message().is_empty()
            && self.session_for_message() > 0
            && !self.is_own()
            && self.closing.is_none()
            && !self.rests_after(wakes)
    }

    fn present_session(&self) -> u32 {
        if self.awaited {
            0
        } else {
            self.session
        }
    }

    /// Whether a caller may act on this worker as its orchestrator would.
    fn may_act(&self, caller: &Caller) -> bool {
        caller.person || caller.worker == self.orchestrator
    }

    /// Whether the worker rests, and why: for the lists and the doors.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rests(&self) -> bool {
        self.missing_worktree
            || self.store_damaged
            || self.host.is_some()
            || self.stopped.is_some()
            || self.halted.is_some()
    }

    /// Whether it is closed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The number of its present session, or none.
    pub fn session(&self) -> u32 {
        self.session
    }

    /// Whether the next session is awaited.
    #[cfg(any(test, feature = "test-support"))]
    pub fn awaits_session(&self) -> bool {
        self.awaited
    }

    /// The ids of the messages that are owed, in the order of acceptance.
    #[cfg(any(test, feature = "test-support"))]
    pub fn owed(&self) -> Vec<String> {
        self.owed.iter().map(|o| o.message.id.clone()).collect()
    }

    /// The present run, or none.
    #[cfg(any(test, feature = "test-support"))]
    pub fn run(&self) -> &str {
        &self.run
    }

    /// The children that are not closed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn children(&self) -> &[String] {
        &self.children
    }

    fn opening(&self, number: u32) -> Opening {
        Opening {
            name: format!("{}.{number}", self.name),
            worker: self.name.clone(),
            kind: self.kind.unwrap_or(Kind::Child),
            role: self.role.clone(),
            orchestrator: self.orchestrator.clone(),
            orchestrator_in_container: self.orchestrator_in_container,
            project: self.project.clone(),
            directory: self.directory.clone(),
            own_directory: self.own_directory,
            branch: self.branch.clone(),
        }
    }

    fn session_wanted(&self, number: u32, starts: Starts, run_goes_on: &str) -> SessionWanted {
        let until = match (&self.stopped, &self.closing) {
            (Some(at), _) => *at,
            (None, Some(c)) => c.until,
            (None, None) => Timestamp::UNIX_EPOCH,
        };
        let starts = match (&self.stopped, starts) {
            (Some(_), _) => Starts::Sleeps,
            (None, _) if self.closing.is_some() => Starts::Sleeps,
            (None, Starts::Rests | Starts::WithMessage) if self.start_at_once => Starts::AtOnce,
            (None, s) => s,
        };
        SessionWanted {
            number,
            starts,
            until,
            opening: self.opening(number),
            setup: self.setup.clone(),
            yes: self.yes_host,
            may_miss: self.may_miss,
            run_goes_on: run_goes_on.to_owned(),
            title: if number == 1 {
                self.title.clone()
            } else {
                String::new()
            },
        }
    }

    fn worker_closed(&self) -> WorkerClosed {
        let mut senders: Vec<String> = Vec::new();
        for o in &self.owed {
            if !senders.contains(&o.message.from) {
                senders.push(o.message.from.clone());
            }
        }
        WorkerClosed {
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
            directory: self.directory.clone(),
            branch: self.branch.clone(),
            own_directory: self.own_directory,
            senders,
            project: self.project.clone(),
        }
    }

    fn news(&self, id: &str, text: &str, now: Timestamp) -> Message {
        Message {
            id: id.to_owned(),
            text: text.to_owned(),
            urgency: Urgency::Wake,
            from: CTXLOOM.to_owned(),
            accepted: now,
            may_wake: false,
            place: 0,
        }
    }

    /// The event that a message makes: the run that it goes to, and whether a start is wanted for it.
    fn accepted(&self, mut message: Message) -> MessageAccepted {
        // Its place in this stream: what "the oldest" means, whatever time the caller read.
        message.place = self.accepted;
        let wakes = message.may_wake;
        MessageAccepted {
            message,
            session: self.session_for_message(),
            name: self.name.clone(),
            run: self.run_for_message(),
            start: self.start_wanted(wakes),
        }
    }

    /// A message of ctxloom to this worker's agent: it is told.
    fn tell(&self, tx: &mut Tx, id: &str, text: &str, now: Timestamp) {
        let message = self.news(id, text, now);
        let accepted = tx.state.accepted(message);
        tx.push(accepted);
    }

    // ---- commands

    /// OpenWorker.
    pub fn open(
        &self,
        cmd: &OpenWorker,
        now: Timestamp,
    ) -> Result<Vec<WorkerEvent>, OpenWorkerRefuses> {
        if worker_rules::check_name(&cmd.name).is_err() {
            return Err(BadName {}.into());
        }
        if self.opened {
            return Err(NameTaken {}.into());
        }
        if !cmd.role_exists {
            return Err(NoSuchRole {}.into());
        }
        if cmd.has_message {
            too_large(&cmd.message)?;
        }
        let mut tx = Tx::new(self);
        tx.push(WorkerOpened {
            name: cmd.name.clone(),
            kind: cmd.kind,
            role: cmd.role.clone(),
            orchestrator: cmd.orchestrator.clone(),
            orchestrator_in_container: cmd.orchestrator_in_container,
            project: cmd.project.clone(),
            title: cmd.title.clone(),
            directory: cmd.directory.clone(),
            may_miss: cmd.may_miss,
        });
        if cmd.has_message {
            let mut message = cmd.message.clone();
            message.accepted = now;
            message.may_wake = cmd.kind != Kind::Own;
            tx.push(MessageAccepted {
                message,
                session: 0,
                name: cmd.name.clone(),
                run: String::new(),
                start: false,
            });
        }
        if cmd.directory.is_empty() {
            tx.push(WorktreeWanted {
                name: cmd.name.clone(),
                project: cmd.project.clone(),
                commit: cmd.commit.clone(),
            });
        } else {
            tx.push_first_session();
        }
        Ok(tx.done())
    }

    /// SendToWorker.
    pub fn send_to(
        &self,
        cmd: &SendToWorker,
        now: Timestamp,
    ) -> Result<Vec<WorkerEvent>, SendToWorkerRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if self.closing.is_some() {
            return Err(IsClosing {}.into());
        }
        too_large(&cmd.message)?;
        // A message whose id is owed already is the same message.
        if self.owed.iter().any(|o| o.message.id == cmd.message.id) {
            return Ok(Vec::new());
        }
        let mut message = cmd.message.clone();
        message.accepted = now;
        // Its own children never wake a worker; a person's own worker only a resume.
        message.may_wake =
            !self.is_own() && (message.from == PERSON || message.from == self.orchestrator);
        let mut tx = Tx::new(self);
        let wakes = message.may_wake;
        let accepted = self.accepted(message);
        tx.push(accepted);
        if wakes {
            tx.after_wake();
        }
        Ok(tx.done())
    }

    /// StopWorker.
    pub fn stop(&self, cmd: &StopWorker) -> Result<Vec<WorkerEvent>, StopWorkerRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if !self.may_act(&cmd.caller) {
            return Err(NotYourChild {}.into());
        }
        // Always the session that lives: also while the next one is awaited, a stop must reach its agent.
        Ok(vec![WorkerStopped {
            session: self.session,
            until: cmd.until,
            name: self.name.clone(),
        }
        .into()])
    }

    /// ResumeWorker.
    pub fn resume(&self, cmd: &ResumeWorker) -> Result<Vec<WorkerEvent>, ResumeWorkerRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if self.closing.is_some() {
            return Err(IsClosing {}.into());
        }
        if self.store_damaged {
            return Err(StoreIsDamaged {}.into());
        }
        let mut tx = Tx::new(self);
        tx.push(WorkerResumed {
            session: self.present_session(),
            may_miss: cmd.may_miss,
            yes: self.yes_host,
            held: self.missing_worktree || self.host.is_some(),
            name: self.name.clone(),
        });
        tx.after_wake();
        Ok(tx.done())
    }

    /// ClearWorker.
    pub fn clear(&self, cmd: &ClearWorker) -> Result<Vec<WorkerEvent>, ClearWorkerRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if !self.may_act(&cmd.caller) {
            return Err(NotYourChild {}.into());
        }
        if self.session == 0 || self.awaited || self.closing.is_some() {
            return Err(NotClearable {}.into());
        }
        Ok(vec![ClearAsked {
            session: self.session,
            name: self.name.clone(),
        }
        .into()])
    }

    /// CloseWorker.
    pub fn close(&self, cmd: &CloseWorker) -> Result<Vec<WorkerEvent>, CloseWorkerRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if !self.may_act(&cmd.caller) {
            return Err(NotYourChild {}.into());
        }
        if !cmd.with_children && !self.children.is_empty() {
            return Err(OpenChildren {
                names: self.children.join(", "),
            }
            .into());
        }
        if self.closing.is_some() {
            return Ok(Vec::new());
        }
        let children = if cmd.with_children {
            self.children.clone()
        } else {
            Vec::new()
        };
        let mut tx = Tx::new(self);
        tx.push(CloseAsked {
            caller: cmd.caller.clone(),
            children,
            until: cmd.until,
            name: self.name.clone(),
        });
        tx.go_on_closing(cmd.until);
        Ok(tx.done())
    }

    /// SetStoreAside.
    pub fn set_store_aside(&self) -> Result<Vec<WorkerEvent>, SetStoreAsideRefuses> {
        if !self.opened {
            return Err(NoSuchWorker {}.into());
        }
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if !self.store_damaged {
            return Err(StoreIsNotDamaged {}.into());
        }
        Ok(vec![StoreAsideWanted {
            name: self.name.clone(),
            session: worker_rules::session_of(&self.damaged.0).to_owned(),
            file: self.damaged.1.clone(),
        }
        .into()])
    }

    /// The names that this worker's agent may write to, for the agent that wrote to one that is out of reach.
    fn reachable(&self) -> Vec<String> {
        let mut names: BTreeSet<String> = self.children.iter().cloned().collect();
        names.extend(self.writers.iter().cloned());
        if !self.orchestrator.is_empty() {
            names.insert(self.orchestrator.clone());
        }
        names.into_iter().collect()
    }

    /// SendMessage: on the host everybody is within reach; in a container its orchestrator, its children, and each one who wrote first.
    pub fn send_message(
        &self,
        cmd: &SendMessage,
        now: Timestamp,
    ) -> Result<Vec<WorkerEvent>, SendMessageRefuses> {
        if self.closed {
            return Err(IsClosed {}.into());
        }
        if cmd.text.len() > MESSAGE_LIMIT {
            return Err(MessageTooLarge {
                size: cmd.text.len() as u64,
                limit: MESSAGE_LIMIT as u64,
            }
            .into());
        }
        let in_reach = self.image.is_empty()
            || cmd.to == self.orchestrator
            || self.children.contains(&cmd.to)
            || self.writers.contains(&cmd.to);
        let mut tx = Tx::new(self);
        if in_reach {
            tx.push(MessageSent {
                to: cmd.to.clone(),
                id: cmd.id.clone(),
                text: cmd.text.clone(),
                urgency: cmd.urgency,
                from: self.name.clone(),
            });
        } else {
            let text = format!(
                "{} is not within reach; you can write to: {}",
                cmd.to,
                self.reachable().join(", ")
            );
            self.tell(&mut tx, &format!("reach:{}", cmd.id), &text, now);
        }
        Ok(tx.done())
    }

    /// OpenChild: kind, orchestrator, project and directory come from this worker, not from the agent.
    pub fn open_child(
        &self,
        cmd: &OpenChild,
        now: Timestamp,
    ) -> Result<Vec<WorkerEvent>, OpenChildRefuses> {
        if self.closing.is_some() || self.closed {
            return Err(IsClosing {}.into());
        }
        if !cmd.role_exists {
            return Err(NoSuchRole {}.into());
        }
        too_large(&cmd.message)?;
        let mut message = cmd.message.clone();
        message.accepted = now;
        message.from = self.name.clone();
        message.may_wake = true;
        Ok(vec![ChildWanted {
            name: cmd.name.clone(),
            role: cmd.role.clone(),
            message,
            title: cmd.title.clone(),
            commit: cmd.commit.clone(),
            same_directory: cmd.same_directory,
            may_miss: cmd.may_miss,
            kind: Kind::Child,
            orchestrator: self.name.clone(),
            orchestrator_in_container: !self.image.is_empty(),
            project: self.project.clone(),
            // Where this worker works: a child that shares it works there, and one that has a worktree of its own starts from what is
            // committed there.
            directory: self.directory.clone(),
        }
        .into()])
    }

    /// AskPerson.
    pub fn ask(&self, cmd: &AskPerson) -> Result<Vec<WorkerEvent>, AskPersonRefuses> {
        // A child that has no children has no one to ask the person for it; an orchestrator, and a person's own worker, do.
        if self.kind == Some(Kind::Child) && self.children.is_empty() {
            return Err(NotFromAChild {}.into());
        }
        let change = !cmd.change.file.is_empty();
        let works_here = self.own_directory || self.kind == Some(Kind::Own);
        if change && !(works_here && inside(&self.directory, &cmd.change.file)) {
            return Err(NotInItsWorktree {}.into());
        }
        if self.questions.iter().any(|q| q.id == cmd.id) {
            return Ok(Vec::new());
        }
        Ok(vec![PersonAsked {
            id: cmd.id.clone(),
            what: if change { Asks::Change } else { Asks::Question },
            text: cmd.text.clone(),
            choices: cmd.choices.clone(),
            until: Timestamp::UNIX_EPOCH,
            change: cmd.change.clone(),
            name: String::new(),
            orchestrator: String::new(),
        }
        .into()])
    }

    // ---- facts

    /// RecordWorktreeMade: with it, in the same step, the first session; or the close, if it is closing.
    pub fn worktree_made(&self, f: &RecordWorktreeMade) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || !self.making {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(WorktreeMade {
            directory: f.directory.clone(),
            branch: f.branch.clone(),
            left_out: f.left_out.clone(),
            name: self.name.clone(),
        });
        tx.session_or_close();
        tx.done()
    }

    /// RecordWorktreeRefused.
    pub fn worktree_refused(&self, f: &RecordWorktreeRefused) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || !self.making {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(WorktreeRefused {
            why: f.why.clone(),
            todo: f.todo.clone(),
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
        });
        if tx.state.closing.is_some() {
            let closed = tx.state.worker_closed();
            tx.push(closed);
        }
        tx.done()
    }

    /// RecordWorktreeEnded: after the close only.
    pub fn worktree_ended(&self, f: &RecordWorktreeEnded) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if !self.closed || !self.own_directory || self.directory.is_empty() {
            return Vec::new();
        }
        vec![WorktreeEnded {
            how: f.how,
            directory: self.directory.clone(),
            keeps: f.keeps.clone(),
            why: f.why.clone(),
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
        }
        .into()]
    }

    /// RecordStoreSetAside.
    pub fn store_set_aside(&self, f: &RecordStoreSetAside) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || !self.store_damaged {
            return Vec::new();
        }
        // It could not be moved: the record is still damaged, and says why; the person can ask again.
        if !f.why.is_empty() {
            return vec![StoreDamaged {
                run: self.damaged.0.clone(),
                unreadable: self.damaged.1.clone(),
                name: self.name.clone(),
                orchestrator: self.orchestrator.clone(),
                why: f.why.clone(),
                problem: String::new(),
            }
            .into()];
        }
        let mut tx = Tx::new(self);
        let still_waits = self.stopped.is_some() || self.halted.is_some() || self.host.is_some();
        tx.push(StoreSetAside {
            r#where: f.r#where.clone(),
            run: self.damaged.0.clone(),
            session: self.present_session(),
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
            still_waits,
        });
        tx.done()
    }

    /// RecordWorkerSetUp: the first time; somewhere else; a model that the person switched; a reason to rest taken off; a run of the next
    /// session, which is kept until that session is the present one. Else nothing. The messages are passed on to each new run of the
    /// present session, all of them, also none: the next message needs its name. Not while it is stopped, closing, or waits for the next
    /// session, and not to a run that it passed them to already.
    pub fn worker_set_up(&self, f: &RecordWorkerSetUp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed {
            return Vec::new();
        }
        let full = !f.setup.program.is_empty();
        let first = full && self.setup.program.is_empty();
        let elsewhere = full && f.image != self.image;
        let switched = !f.setup.model.is_empty() && f.setup.model != self.setup.model;
        let off = self.halted.is_some() || self.host.is_some();
        let next_session = session_number(&f.run) > self.session;
        let kept = next_session && self.next_run != f.run;
        let names_a_run = full || f.setup.model.is_empty();
        let passes = names_a_run
            && !next_session
            && f.run != self.passed_run
            && self.stopped.is_none()
            && self.closing.is_none()
            && !self.awaited
            && session_number(&f.run) >= self.session;
        let mut tx = Tx::new(self);
        if first || elsewhere || switched || off || kept {
            tx.push(WorkerSetUp {
                run: f.run.clone(),
                setup: f.setup.clone(),
                image: f.image.clone(),
            });
        }
        if passes {
            let passed = tx.state.passed_on(&f.run);
            tx.push(passed);
        }
        tx.done()
    }

    /// RecordStartRefused: a question for the host if a yes would allow it, none is open and the worker is not stopped; else it halts.
    pub fn start_refused(&self, f: &RecordStartRefused) -> Vec<WorkerEvent> {
        if !self.opened || self.closed {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        if f.yes_would_allow && self.stopped.is_none() {
            if self.host.is_none() {
                tx.push(PersonAsked {
                    id: format!("host:{}", f.run),
                    what: Asks::Host,
                    text: String::new(),
                    choices: Vec::new(),
                    until: f.until,
                    change: empty_change(),
                    name: self.name.clone(),
                    orchestrator: self.orchestrator.clone(),
                });
            }
        } else {
            tx.push(self.halted_event(HaltWhy::Refused, f.why, &f.detail));
        }
        tx.done()
    }

    /// What is owed and not done with, in the order that it was accepted: what the person is shown as waiting.
    pub fn waiting(&self) -> Vec<Message> {
        self.owed.iter().map(|o| o.message.clone()).collect()
    }

    /// All that is owed, passed to `run`: the most urgent first, then the oldest, each with whether it was passed to a run before.
    fn passed_on(&self, run: &str) -> MessagesPassedOn {
        let mut owed: Vec<&Owed> = self.owed.iter().collect();
        // A stable sort of what is owed, which is in the order of acceptance: the oldest is the one accepted first, whatever time each
        // carries.
        owed.sort_by_key(|o| std::cmp::Reverse(rank(o.message.urgency)));
        MessagesPassedOn {
            name: self.name.clone(),
            run: run.to_owned(),
            messages: owed
                .into_iter()
                .map(|o| Passed {
                    message: o.message.clone(),
                    passed_before: o.passed_before,
                })
                .collect(),
        }
    }

    fn halted_event(&self, why: HaltWhy, refused: RefusedWhy, detail: &str) -> WorkerHalted {
        WorkerHalted {
            why,
            refused,
            detail: detail.to_owned(),
            since: Timestamp::UNIX_EPOCH,
            tries: 0,
            cause: String::new(),
            r#where: String::new(),
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
        }
    }

    /// RecordSessionGivenUp.
    pub fn session_given_up(&self, f: &RecordSessionGivenUp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed {
            return Vec::new();
        }
        let mut halted = self.halted_event(
            if f.unsettled {
                HaltWhy::OldAgentRuns
            } else {
                HaltWhy::GivenUp
            },
            RefusedWhy::Other,
            "",
        );
        halted.since = f.since;
        halted.tries = f.tries;
        halted.cause = f.cause.clone();
        halted.r#where = f.r#where.clone();
        vec![halted.into()]
    }

    /// RecordSessionEnded.
    pub fn session_ended(&self, f: &RecordSessionEnded, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        // An earlier session than the present one: nothing.
        if f.session < self.session {
            return tx.done();
        }
        let next = f.session + 1;
        // While children are waited for, the session ends as it would, and the last child that reports ends the next one.
        let children_wait = self.closing.as_ref().is_some_and(|c| !c.waiting.is_empty());
        if self.closing.is_none() || children_wait {
            let starts = if f.run_goes_on.is_empty() && !self.owed.is_empty() && !self.is_own() {
                Starts::WithMessage
            } else {
                Starts::Rests
            };
            let wanted = self.session_wanted(next, starts, &f.run_goes_on);
            tx.push(wanted);
            // A run that goes on in it has reported already, and the end of the session before it is known now: both.
            let known = !f.run_goes_on.is_empty()
                && self.next_run == f.run_goes_on
                && self.stopped.is_none()
                && self.closing.is_none();
            if known {
                let passed = tx.state.passed_on(&f.run_goes_on);
                tx.push(passed);
            }
        } else if f.run_goes_on.is_empty() {
            let closed = tx.state.worker_closed();
            tx.push(closed);
        } else {
            let wanted = self.session_wanted(next, Starts::Rests, &f.run_goes_on);
            tx.push(wanted);
            let until = self.closing.as_ref().map_or(now, |c| c.until);
            tx.push(SessionEndWanted {
                session: next,
                until,
                name: self.name.clone(),
            });
        }
        tx.done()
    }

    /// RecordMessagesSettled: what a turn answered is owed no more; what a cut turn had taken only if it was cut on purpose, or this worker
    /// stopped or cleared that very run (a killed runner need not have heard of it). Nothing for an id that is off already.
    pub fn messages_settled(&self, f: &RecordMessagesSettled) -> Vec<WorkerEvent> {
        if !self.opened || self.closed {
            return Vec::new();
        }
        let cut_counts = f.on_purpose || (!f.run.is_empty() && f.run == self.stopped_run);
        let mut ids: Vec<String> = Vec::new();
        let candidates = f
            .answered
            .iter()
            .map(|id| (id, true))
            .chain(f.cut.iter().map(|id| (id, cut_counts)));
        for (id, counts) in candidates {
            // A message that came after the stop is not what the stop cut, though the run that it is on its way to may have taken it.
            let counts = counts
                && self
                    .owed
                    .iter()
                    .any(|o| &o.message.id == id && (!o.after_stop || f.answered.contains(id)));
            if counts && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        if ids.is_empty() {
            return Vec::new();
        }
        vec![MessagesSettled { ids }.into()]
    }

    /// RecordMessagesLeft: the present run refused, since it is ending or over. Nothing if that run is no longer the present one.
    pub fn messages_left(&self, f: &RecordMessagesLeft) -> Vec<WorkerEvent> {
        if !self.opened || self.closed || f.run.is_empty() || self.run != f.run {
            return Vec::new();
        }
        vec![MessagesLeft {
            run: f.run.clone(),
            session: self.session,
            name: self.name.clone(),
            start: self.start_wanted_after_left(),
        }
        .into()]
    }

    /// RecordStoreDamaged: nothing if it is known to be damaged.
    pub fn store_damaged(&self, f: &RecordStoreDamaged) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || self.store_damaged {
            return Vec::new();
        }
        vec![StoreDamaged {
            run: f.run.clone(),
            unreadable: f.unreadable.clone(),
            name: self.name.clone(),
            orchestrator: self.orchestrator.clone(),
            why: String::new(),
            problem: f.problem.clone(),
        }
        .into()]
    }

    /// RecordPersonAnswered: facts of the person are taken after the close, too, but only what is still open.
    pub fn person_answered(&self, f: &RecordPersonAnswered, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        let Some(q) = self.questions.iter().find(|q| q.id == f.id) else {
            return Vec::new();
        };
        let yes = f.answer == "yes";
        let mut tx = Tx::new(self);
        let held = self.missing_worktree || self.store_damaged || self.stopped.is_some();
        tx.push(PersonAnswered {
            id: f.id.clone(),
            answer: f.answer.clone(),
            who: f.who.clone(),
            what: q.what,
            session: if q.what == Asks::Host && yes {
                self.present_session()
            } else {
                0
            },
            held: q.what == Asks::Host && yes && held,
            directory: if q.what == Asks::Change && yes {
                self.directory.clone()
            } else {
                String::new()
            },
            change: q.change.clone().unwrap_or_else(empty_change),
            name: self.name.clone(),
        });
        match (q.what, yes) {
            (Asks::Host, true) => {}
            (Asks::Host, false) => {
                let halted = self.halted_event(HaltWhy::Refused, RefusedWhy::NeedsTheHost, "no");
                tx.push(halted);
            }
            (Asks::Question, _) | (Asks::Change, false) => {
                self.tell(&mut tx, &format!("answer:{}", f.id), &f.answer, now);
            }
            _ => {}
        }
        tx.done()
    }

    /// RecordChangeMade: its agent is told whether the change was written.
    pub fn change_made(&self, f: &RecordChangeMade, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        let failed = format!("the change was not written: {}", f.why);
        let text = if !f.why.is_empty() {
            failed.as_str()
        } else if f.written {
            "the change was written"
        } else {
            "the change was not written, since the file had changed"
        };
        self.tell(&mut tx, &format!("change:{}", f.id), text, now);
        tx.done()
    }

    /// RecordEntryDismissed: also after the close.
    pub fn entry_dismissed(&self, f: &RecordEntryDismissed) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        vec![EntryDismissed {
            entry: f.entry.clone(),
        }
        .into()]
    }

    /// RecordChildNotOpened.
    pub fn child_not_opened(&self, f: &RecordChildNotOpened, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || !self.children.contains(&f.child) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(ChildNotOpened {
            child: f.child.clone(),
        });
        let until = tx
            .state
            .closing
            .as_ref()
            .map_or(Timestamp::UNIX_EPOCH, |c| c.until);
        tx.go_on_closing(until);
        let text = format!("{} was not opened: {}", f.child, f.why);
        self.tell(
            &mut tx,
            &format!("child-not-opened:{}", f.child),
            &text,
            now,
        );
        tx.done()
    }

    /// RecordChildClosed: the last one of a close goes on with it.
    pub fn child_closed(&self, f: &RecordChildClosed) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed || !self.children.contains(&f.child) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(ChildClosed {
            child: f.child.clone(),
        });
        let until = tx
            .state
            .closing
            .as_ref()
            .map_or(Timestamp::UNIX_EPOCH, |c| c.until);
        tx.go_on_closing(until);
        tx.done()
    }

    /// RecordNews.
    pub fn news_fact(&self, f: &RecordNews, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if self.closed {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        let text = format!("{}: {}. {}", f.about, f.what, f.todo);
        self.tell(&mut tx, &format!("news:{}", f.id), &text, now);
        tx.done()
    }

    /// The alarms `close` and `person`: each says only that a time came.
    pub fn alarm(&self, id: &str, at: Timestamp, now: Timestamp) -> Vec<WorkerEvent> {
        if !self.opened {
            return Vec::new();
        }
        if id == "close" {
            return self.alarm_close(at, now);
        }
        let Some(question) = id.strip_prefix("person:") else {
            return Vec::new();
        };
        let Some(q) = self.questions.iter().find(|q| q.id == question) else {
            return Vec::new();
        };
        if q.what != Asks::Host || q.until != at {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(PersonAnswered {
            id: q.id.clone(),
            answer: "declined".to_owned(),
            who: CTXLOOM.to_owned(),
            what: Asks::Host,
            session: 0,
            held: false,
            directory: String::new(),
            change: empty_change(),
            name: self.name.clone(),
        });
        let halted = self.halted_event(HaltWhy::Refused, RefusedWhy::NeedsTheHost, "unanswered");
        tx.push(halted);
        tx.done()
    }

    fn alarm_close(&self, at: Timestamp, now: Timestamp) -> Vec<WorkerEvent> {
        let Some(c) = &self.closing else {
            return Vec::new();
        };
        if c.until != at || self.closed {
            return Vec::new();
        }
        if !c.waiting.is_empty() {
            return vec![CloseFailed {
                children: c.waiting.clone(),
                caller: c.caller.clone(),
                name: self.name.clone(),
            }
            .into()];
        }
        vec![CloseDelayed {
            // A directory that is being made has no session: nothing is asked of one.
            session: if self.making { 0 } else { self.session },
            until: plus(now, CLOSE_RETRY),
            caller: c.caller.clone(),
            first: c.delays == 0,
            name: self.name.clone(),
        }
        .into()]
    }
}

impl Tx {
    /// The first session of a worker that needs no worktree.
    fn push_first_session(&mut self) {
        let s = &self.state;
        let starts = if s.is_own() || s.owed.is_empty() {
            Starts::Rests
        } else {
            Starts::WithMessage
        };
        let wanted = s.session_wanted(1, starts, "");
        self.push(wanted);
    }

    /// A worktree has been made: the first session, which sleeps if the worker was stopped meanwhile; or the close, if it is closing.
    fn session_or_close(&mut self) {
        if self.state.closing.is_some() {
            let closed = self.state.worker_closed();
            self.push(closed);
        } else {
            self.push_first_session();
        }
    }
}

/// The number of the session that a run belongs to (`brisk-copper-moth.2.1` is of session 2); 0 for a name that has none.
fn session_number(run: &str) -> u32 {
    worker_rules::session_of(run)
        .rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn rank(urgency: Urgency) -> u8 {
    match urgency {
        Urgency::Wake => 1,
        Urgency::Steer => 2,
        Urgency::Urgent => 3,
        Urgency::Interrupt => 4,
    }
}

/// A message of more than the limit is refused at once, before anything is recorded.
fn too_large(message: &Message) -> Result<(), MessageTooLarge> {
    if message.text.len() > MESSAGE_LIMIT {
        return Err(MessageTooLarge {
            size: message.text.len() as u64,
            limit: MESSAGE_LIMIT as u64,
        });
    }
    Ok(())
}

fn empty_change() -> Change {
    Change {
        file: String::new(),
        old_id: String::new(),
        new_text: String::new(),
        reason: String::new(),
    }
}

impl Worker for DefaultWorker {
    fn open_worker(
        &self,
        c: &OpenWorker,
        ctx: &Context,
    ) -> Result<OpenWorkerEmits<Self>, Failed<OpenWorkerRefuses>> {
        self.open(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    WorkerEvent,
                    OpenWorkerEmits,
                    WorkerOpened,
                    MessageAccepted,
                    WorktreeWanted,
                    SessionWanted
                )(events)
                .map_err(Failed::from)
            })
    }
    fn send_to_worker(
        &self,
        c: &SendToWorker,
        ctx: &Context,
    ) -> Result<SendToWorkerEmits<Self>, Failed<SendToWorkerRefuses>> {
        self.send_to(c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(
                    WorkerEvent,
                    SendToWorkerEmits,
                    MessageAccepted,
                    WorktreeWanted
                )(events)
                .map_err(Failed::from)
            })
    }
    fn stop_worker(
        &self,
        c: &StopWorker,
        _: &Context,
    ) -> Result<StopWorkerEmits<Self>, Failed<StopWorkerRefuses>> {
        self.stop(c).map_err(Failed::from).and_then(|events| {
            emits!(WorkerEvent, StopWorkerEmits, WorkerStopped)(events).map_err(Failed::from)
        })
    }
    fn resume_worker(
        &self,
        c: &ResumeWorker,
        _: &Context,
    ) -> Result<ResumeWorkerEmits<Self>, Failed<ResumeWorkerRefuses>> {
        self.resume(c).map_err(Failed::from).and_then(|events| {
            emits!(
                WorkerEvent,
                ResumeWorkerEmits,
                WorkerResumed,
                WorktreeWanted
            )(events)
            .map_err(Failed::from)
        })
    }
    fn clear_worker(
        &self,
        c: &ClearWorker,
        _: &Context,
    ) -> Result<ClearWorkerEmits<Self>, Failed<ClearWorkerRefuses>> {
        self.clear(c).map_err(Failed::from).and_then(|events| {
            emits!(WorkerEvent, ClearWorkerEmits, ClearAsked)(events).map_err(Failed::from)
        })
    }
    fn close_worker(
        &self,
        c: &CloseWorker,
        _: &Context,
    ) -> Result<CloseWorkerEmits<Self>, Failed<CloseWorkerRefuses>> {
        self.close(c).map_err(Failed::from).and_then(|events| {
            emits!(
                WorkerEvent,
                CloseWorkerEmits,
                CloseAsked,
                SessionEndWanted,
                WorkerClosed
            )(events)
            .map_err(Failed::from)
        })
    }
    fn set_store_aside(
        &self,
        _: &SetStoreAside,
        _: &Context,
    ) -> Result<SetStoreAsideEmits<Self>, Failed<SetStoreAsideRefuses>> {
        DefaultWorker::set_store_aside(self)
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(WorkerEvent, SetStoreAsideEmits, StoreAsideWanted)(events)
                    .map_err(Failed::from)
            })
    }
    fn send_message(
        &self,
        c: &SendMessage,
        ctx: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<SendMessageRefuses>> {
        DefaultWorker::send_message(self, c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(WorkerEvent, SendMessageEmits, MessageSent, MessageAccepted)(events)
                    .map_err(Failed::from)
            })
    }
    fn open_child(
        &self,
        c: &OpenChild,
        ctx: &Context,
    ) -> Result<OpenChildEmits<Self>, Failed<OpenChildRefuses>> {
        DefaultWorker::open_child(self, c, ctx.recorded_at())
            .map_err(Failed::from)
            .and_then(|events| {
                emits!(WorkerEvent, OpenChildEmits, ChildWanted)(events).map_err(Failed::from)
            })
    }
    fn ask_person(
        &self,
        c: &AskPerson,
        _: &Context,
    ) -> Result<AskPersonEmits<Self>, Failed<AskPersonRefuses>> {
        self.ask(c).map_err(Failed::from).and_then(|events| {
            emits!(WorkerEvent, AskPersonEmits, PersonAsked)(events).map_err(Failed::from)
        })
    }
    fn record_worktree_made(
        &self,
        f: &RecordWorktreeMade,
        _: &Context,
    ) -> Result<RecordWorktreeMadeEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordWorktreeMadeEmits,
            WorktreeMade,
            SessionWanted,
            WorkerClosed
        )(self.worktree_made(f))
    }
    fn record_worktree_refused(
        &self,
        f: &RecordWorktreeRefused,
        _: &Context,
    ) -> Result<RecordWorktreeRefusedEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordWorktreeRefusedEmits,
            WorktreeRefused,
            WorkerClosed
        )(self.worktree_refused(f))
    }
    fn record_worktree_ended(
        &self,
        f: &RecordWorktreeEnded,
        _: &Context,
    ) -> Result<RecordWorktreeEndedEmits, Bug> {
        emits!(WorkerEvent, RecordWorktreeEndedEmits, WorktreeEnded)(self.worktree_ended(f))
    }
    fn record_store_set_aside(
        &self,
        f: &RecordStoreSetAside,
        _: &Context,
    ) -> Result<RecordStoreSetAsideEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordStoreSetAsideEmits,
            StoreSetAside,
            StoreDamaged
        )(self.store_set_aside(f))
    }
    fn record_worker_set_up(
        &self,
        f: &RecordWorkerSetUp,
        _: &Context,
    ) -> Result<RecordWorkerSetUpEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordWorkerSetUpEmits,
            WorkerSetUp,
            MessagesPassedOn
        )(self.worker_set_up(f))
    }
    fn record_start_refused(
        &self,
        f: &RecordStartRefused,
        _: &Context,
    ) -> Result<RecordStartRefusedEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordStartRefusedEmits,
            PersonAsked,
            WorkerHalted
        )(self.start_refused(f))
    }
    fn record_session_given_up(
        &self,
        f: &RecordSessionGivenUp,
        _: &Context,
    ) -> Result<RecordSessionGivenUpEmits, Bug> {
        emits!(WorkerEvent, RecordSessionGivenUpEmits, WorkerHalted)(self.session_given_up(f))
    }
    fn record_session_ended(
        &self,
        f: &RecordSessionEnded,
        ctx: &Context,
    ) -> Result<RecordSessionEndedEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordSessionEndedEmits,
            SessionWanted,
            SessionEndWanted,
            WorkerClosed,
            MessagesPassedOn
        )(self.session_ended(f, ctx.recorded_at()))
    }
    fn record_messages_settled(
        &self,
        f: &RecordMessagesSettled,
        _: &Context,
    ) -> Result<RecordMessagesSettledEmits, Bug> {
        emits!(WorkerEvent, RecordMessagesSettledEmits, MessagesSettled)(self.messages_settled(f))
    }
    fn record_messages_left(
        &self,
        f: &RecordMessagesLeft,
        _: &Context,
    ) -> Result<RecordMessagesLeftEmits, Bug> {
        emits!(WorkerEvent, RecordMessagesLeftEmits, MessagesLeft)(self.messages_left(f))
    }
    fn record_store_damaged(
        &self,
        f: &RecordStoreDamaged,
        _: &Context,
    ) -> Result<RecordStoreDamagedEmits, Bug> {
        emits!(WorkerEvent, RecordStoreDamagedEmits, StoreDamaged)(self.store_damaged(f))
    }
    fn record_person_answered(
        &self,
        f: &RecordPersonAnswered,
        ctx: &Context,
    ) -> Result<RecordPersonAnsweredEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordPersonAnsweredEmits,
            PersonAnswered,
            WorkerHalted,
            MessageAccepted
        )(self.person_answered(f, ctx.recorded_at()))
    }
    fn record_change_made(
        &self,
        f: &RecordChangeMade,
        ctx: &Context,
    ) -> Result<RecordChangeMadeEmits, Bug> {
        emits!(WorkerEvent, RecordChangeMadeEmits, MessageAccepted)(
            self.change_made(f, ctx.recorded_at()),
        )
    }
    fn record_entry_dismissed(
        &self,
        f: &RecordEntryDismissed,
        _: &Context,
    ) -> Result<RecordEntryDismissedEmits, Bug> {
        emits!(WorkerEvent, RecordEntryDismissedEmits, EntryDismissed)(self.entry_dismissed(f))
    }
    fn record_child_not_opened(
        &self,
        f: &RecordChildNotOpened,
        ctx: &Context,
    ) -> Result<RecordChildNotOpenedEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordChildNotOpenedEmits,
            ChildNotOpened,
            MessageAccepted
        )(self.child_not_opened(f, ctx.recorded_at()))
    }
    fn record_child_closed(
        &self,
        f: &RecordChildClosed,
        _: &Context,
    ) -> Result<RecordChildClosedEmits, Bug> {
        emits!(
            WorkerEvent,
            RecordChildClosedEmits,
            ChildClosed,
            SessionEndWanted,
            WorkerClosed
        )(self.child_closed(f))
    }
    fn record_news(&self, f: &RecordNews, ctx: &Context) -> Result<RecordNewsEmits, Bug> {
        emits!(WorkerEvent, RecordNewsEmits, MessageAccepted)(self.news_fact(f, ctx.recorded_at()))
    }
    fn record_alarm(&self, f: &RecordAlarm, ctx: &Context) -> Result<WorkerRecordAlarmEmits, Bug> {
        emits!(
            WorkerEvent,
            WorkerRecordAlarmEmits,
            CloseFailed,
            CloseDelayed,
            PersonAnswered,
            WorkerHalted
        )(self.alarm(&f.alarm_id, f.at, ctx.recorded_at()))
    }
    apply_by_fold!(
        apply_worker_opened(WorkerOpened),
        apply_worktree_wanted(WorktreeWanted),
        apply_worktree_made(WorktreeMade),
        apply_worktree_refused(WorktreeRefused),
        apply_session_wanted(SessionWanted),
        apply_message_accepted(MessageAccepted),
        apply_messages_passed_on(MessagesPassedOn),
        apply_messages_settled(MessagesSettled),
        apply_messages_left(MessagesLeft),
        apply_worker_stopped(WorkerStopped),
        apply_worker_resumed(WorkerResumed),
        apply_worker_set_up(WorkerSetUp),
        apply_worker_halted(WorkerHalted),
        apply_store_damaged(StoreDamaged),
        apply_store_aside_wanted(StoreAsideWanted),
        apply_store_set_aside(StoreSetAside),
        apply_person_asked(PersonAsked),
        apply_person_answered(PersonAnswered),
        apply_entry_dismissed(EntryDismissed),
        apply_clear_asked(ClearAsked),
        apply_close_asked(CloseAsked),
        apply_close_failed(CloseFailed),
        apply_close_delayed(CloseDelayed),
        apply_session_end_wanted(SessionEndWanted),
        apply_worker_closed(WorkerClosed),
        apply_worktree_ended(WorktreeEnded),
        apply_message_sent(MessageSent),
        apply_child_wanted(ChildWanted),
        apply_child_not_opened(ChildNotOpened),
        apply_child_closed(ChildClosed),
    );
}

/// This crate's en-US messages, under the name that the codes of its refusals begin with.
pub const EN_US: (&str, &str) = (
    "ctxloom-next-worker-v2",
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every refusal, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn angzarr_embedded::coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(NameTaken {}),
        Box::new(NoSuchWorker {}),
        Box::new(BadName {}),
        Box::new(NoSuchRole {}),
        Box::new(IsClosed {}),
        Box::new(IsClosing {}),
        Box::new(NotYourChild {}),
        Box::new(StoreIsDamaged {}),
        Box::new(NotClearable {}),
        Box::new(OpenChildren {
            names: "a, b".to_owned(),
        }),
        Box::new(StoreIsNotDamaged {}),
        Box::new(NotInItsWorktree {}),
        Box::new(NotFromAChild {}),
        Box::new(MessageTooLarge { size: 2, limit: 1 }),
    ]
}

#[cfg(test)]
#[path = "default_worker.test.rs"]
mod tests;
