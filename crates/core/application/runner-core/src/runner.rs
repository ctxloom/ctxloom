//! The runner's machine.
//!
//! Its engine is in one [`Phase`]. An end the runner meant (a close, a stop,
//! `ready_to_die`, the one-turn end, the grace's kill) is marked BEFORE the
//! runner acts on it, so the exit that follows is an end and never a crash.
//! A crash is restarted by the policy, after its backoff on the clock, unless
//! the engine was already warned of an outage: then the restart waits for the
//! link to come back inside the grace, or never happens.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use run_ports::{ChildError, ChildObservation, Exit};

use crate::context::{Face, LaunchContext, OutageState, RestartMode};
use crate::error::RunnerError;
use crate::fact::{Applied, Cause, Fact, Killed, Message, Queued, Took, Up};
use crate::filter::Filter;
use crate::ports::{Clock, Engine, Link};
use crate::warning;

/// Where the engine is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    /// Not started yet.
    Unstarted,
    Running,
    /// It crashed; it is started again at `due`.
    Restarting {
        due: Duration,
        exit: Exit,
    },
    /// It crashed after the outage's warning: started again only if the
    /// link comes back inside the grace.
    Declined {
        exit: Exit,
    },
    /// Ended for good.
    Ended,
}

/// The daemon's absence.
#[derive(Clone, Copy, Debug)]
struct Absence {
    since: Duration,
    /// When the engine was warned: the grace runs from then.
    warned_at: Option<Duration>,
}

/// One session's runner.
pub struct Runner<E: Engine, L: Link, C: Clock> {
    context: LaunchContext,
    filter: Filter,
    engine: E,
    link: L,
    clock: C,
    phase: Phase,
    /// The engine's end was meant: its exit is never a crash.
    intended: bool,
    turn_open: bool,
    /// The engine's own conversation, resumed by a restart.
    native_id: Option<String>,
    /// Every close and stop acted on, by cause, kept across the engine's
    /// restarts.
    applied: BTreeSet<Cause>,
    /// Every message fed, by its turn's cause and its id, kept across the
    /// engine's restarts and seeded from the outbox at construction. What
    /// the outbox holds is RECORDED fed: the record is written before the
    /// engine is told, so a message recorded and not told is not told again
    /// (rule 6: at most once).
    fed: BTreeSet<(Cause, String)>,
    /// Every message whose fed record was sent up in this process: a message
    /// the engine refused and is fed again is recorded once.
    recorded: BTreeSet<(Cause, String)>,
    /// The messages the engine only holds, by cause, until its turn start
    /// names them or it exits.
    engine_held: Vec<(Cause, String)>,
    /// How many engine exits lost held messages: the ordinal of the next
    /// loss's record.
    held_losses: u32,
    /// Each turn whose engine refused a message not taken since: that
    /// message, which every later one of the turn waits behind.
    refusing: BTreeMap<Cause, String>,
    /// When each restart inside the policy's window was made.
    restarts: Vec<Duration>,
    attached: bool,
    absence: Option<Absence>,
    outages: u32,
    /// The start of the stderr of the engine's last exit: its last words, which the run's end
    /// carries if that exit ends it.
    exit_detail: String,
    /// Facts not yet sent, in the order they happened.
    held: VecDeque<Fact>,
    /// The grant of one outage warning the daemon recorded at the current
    /// attach: spent by the first warning, so a second outage of the same
    /// attach warns nobody.
    warn_grant: Option<Cause>,
    /// Every grant acted on, so a grant sent again is not armed again.
    granted: BTreeSet<Cause>,
    /// The outage whose warning the engine was given and not yet told
    /// withdrawn: the daemon's record that it is back pays it.
    withdrawal_owed: Option<u32>,
    /// Every withdrawal page acted on.
    withdrawn: BTreeSet<Cause>,
}

impl<E: Engine, L: Link, C: Clock> Runner<E, L, C> {
    /// A runner attached to its daemon, its engine not yet started.
    /// `outbox` is what its outbox still holds from an earlier run of this
    /// session's runner: the messages of its `TurnFed` records are fed
    /// already, so a `Feed` the daemon sends again answers [`Queued::Already`].
    pub fn new(
        context: LaunchContext,
        engine: E,
        link: L,
        clock: C,
        outbox: impl IntoIterator<Item = Fact>,
    ) -> Self {
        let filter = Filter::new(context.grant.clone());
        Runner {
            context,
            filter,
            engine,
            link,
            clock,
            phase: Phase::Unstarted,
            intended: false,
            turn_open: false,
            native_id: None,
            applied: BTreeSet::new(),
            fed: outbox
                .into_iter()
                .flat_map(|fact| match fact {
                    Fact::TurnFed { cause, message_ids } => message_ids
                        .into_iter()
                        .map(|id| (cause.clone(), id))
                        .collect(),
                    _ => Vec::new(),
                })
                .collect(),
            recorded: BTreeSet::new(),
            engine_held: Vec::new(),
            held_losses: 0,
            exit_detail: String::new(),
            refusing: BTreeMap::new(),
            restarts: Vec::new(),
            attached: true,
            absence: None,
            outages: 0,
            held: VecDeque::new(),
            warn_grant: None,
            granted: BTreeSet::new(),
            withdrawal_owed: None,
            withdrawn: BTreeSet::new(),
        }
    }

    /// Start the engine the context names.
    pub fn start(&mut self) {
        if self.phase != Phase::Unstarted {
            return;
        }
        match self.engine.start(&self.context.launch, None) {
            Ok(pid) => {
                self.phase = Phase::Running;
                self.emit(Fact::RunnerStarted { pid });
            }
            Err(error) => self.unstartable(error),
        }
    }

    /// Give the engine `message` of the turn `cause` queued, once, as its
    /// delivery says. The message is recorded fed BEFORE the engine is told
    /// (rule 6: record, then hand): a runner that dies between the two has
    /// recorded a message it never gave, and its re-host does not give it
    /// either, so the engine is told a message at most once. A message the
    /// engine refuses stays recorded, and is told again when the daemon sends
    /// it again. A message behind one of its turn the engine refused is
    /// refused too, so none overtakes it: the daemon sends them again, in
    /// order.
    pub fn feed(&mut self, cause: Cause, message: Message) -> Took {
        let key = (cause, message.id.clone());
        if self.fed.contains(&key) {
            return Took::Queued(Queued::Already);
        }
        let (cause, id) = key;
        if self.phase != Phase::Running || self.intended {
            return Took::NoEngine;
        }
        if let Some(refused) = self.refusing.get(&cause).filter(|first| **first != id) {
            let behind = RunnerError::FeedBehindRefused {
                refused: refused.clone(),
            };
            return Took::Refused {
                why: coded_diagnostic::Diagnostic::code(&behind).to_string(),
            };
        }
        if self.recorded.insert((cause.clone(), id.clone())) {
            self.emit(Fact::TurnFed {
                cause: cause.clone(),
                message_ids: vec![id.clone()],
            });
        }
        match self.engine.tell(&cause, &message) {
            Err(why) => {
                self.refusing.insert(cause, id);
                Took::Refused { why }
            }
            Ok(queued) => {
                self.refusing.remove(&cause);
                if matches!(queued, Queued::Written | Queued::Interrupting) {
                    self.turn_open = true;
                }
                if queued == Queued::Held {
                    self.engine_held.push((cause, id));
                } else {
                    self.fed.insert((cause, id));
                }
                Took::Queued(queued)
            }
        }
    }

    /// End the engine gracefully, for good.
    pub fn close(&mut self, cause: Cause) -> Applied {
        self.end_for_good(cause, Engine::end)
    }

    /// Kill the engine, for good.
    pub fn stop(&mut self, cause: Cause) -> Applied {
        self.end_for_good(cause, Engine::kill)
    }

    /// Cut the turn in flight, once for `cause`; the engine lives. Not
    /// applicable with no turn in flight.
    pub fn interrupt(&mut self, cause: Cause) -> Applied {
        if self.applied.contains(&cause) || self.phase != Phase::Running || !self.turn_open {
            return Applied::NotApplicable;
        }
        self.engine.interrupt(&cause);
        self.applied.insert(cause);
        Applied::Done
    }

    /// Hand the engine the clear `clear_id`, once for `cause`: recorded
    /// handed first. Not applicable unless the engine is running.
    pub fn clear(&mut self, clear_id: &str, cause: Cause) -> Applied {
        if self.applied.contains(&cause) || self.phase != Phase::Running {
            return Applied::NotApplicable;
        }
        self.emit(Fact::ClearHanded {
            clear_id: clear_id.to_string(),
        });
        self.engine.clear(clear_id, &cause);
        self.applied.insert(cause);
        Applied::Done
    }

    /// The engine called `ready_to_die`.
    pub fn ready_to_die(&mut self) {
        if self.phase != Phase::Running || self.intended {
            return;
        }
        self.intended = true;
        self.engine.end();
        self.emit(Fact::ReadyToDie);
    }

    /// The engine said `observation`.
    pub fn observe(&mut self, observation: ChildObservation) {
        match observation {
            ChildObservation::Started { native_id } => {
                let fact = crate::verified(
                    self.context.expected_session.as_deref(),
                    Fact::EngineSessionBound { native_id },
                );
                match fact {
                    Fact::EngineSessionBound { native_id } => {
                        self.native_id = Some(native_id.clone());
                        self.emit(Fact::EngineSessionBound { native_id });
                    }
                    // The engine named another session than the one set: the
                    // run fails loudly and the engine is killed; its exit is
                    // the end already told.
                    failed => {
                        self.intended = true;
                        self.engine.kill();
                        self.emit(failed);
                        self.phase = Phase::Ended;
                    }
                }
            }
            ChildObservation::Cleared { native_id } => {
                if let Some(id) = &native_id {
                    self.native_id = Some(id.clone());
                }
                self.emit(Fact::ConversationCleared { native_id });
            }
            ChildObservation::TurnStarted { message_ids } => {
                self.engine_held.retain(|(_, id)| !message_ids.contains(id));
                self.emit(Fact::TurnStarted { message_ids });
            }
            ChildObservation::TurnEnded {
                message_ids,
                outcome,
            } => {
                // The engine ended the turn: what it held for it was written
                // to the engine (its adapter writes a held message itself),
                // so an exit after this is not an exit holding it.
                self.engine_held.retain(|(_, id)| !message_ids.contains(id));
                self.turn_ended(message_ids, outcome);
            }
            ChildObservation::InterruptAnswered { .. }
            | ChildObservation::LimitReached { .. }
            | ChildObservation::Said { .. } => {}
            ChildObservation::Exited { .. } if self.phase == Phase::Ended => {}
            ChildObservation::Exited { exit, detail } => {
                self.exit_detail = detail;
                self.exited(exit);
            }
        }
    }

    /// The daemon recorded the grant of one outage warning, `grant`, at this
    /// attach: the right to warn the engine once when the daemon is gone. A
    /// grant already acted on is not armed again (a resend).
    pub fn grant_warning(&mut self, grant: Cause) {
        if self.granted.insert(grant.clone()) {
            self.warn_grant = Some(grant);
        }
    }

    /// The daemon recorded, at the re-attach, that it is back after an
    /// outage that warned the engine, and cites the page: the engine is told
    /// the warning is withdrawn, once. An outage that gave no warning owes no
    /// withdrawal, and a page cited again tells nothing more.
    pub fn withdraw_warning(&mut self, page: Cause) {
        if !self.withdrawn.insert(page.clone()) {
            return;
        }
        let Some(outage) = self.withdrawal_owed.take() else {
            return;
        };
        if self.phase == Phase::Running && !self.intended {
            let _ = self.engine.withdraw(&page, &warning::withdrawn(outage));
        }
    }

    /// What the runner holds of the daemon's absence, as a hello says it.
    pub fn outage_state(&self) -> OutageState {
        match self.absence {
            None => OutageState::Attached,
            Some(Absence {
                warned_at: None, ..
            }) => OutageState::Detached,
            Some(_) => OutageState::Grace,
        }
    }

    /// The link to the daemon broke.
    pub fn severed(&mut self) {
        if !self.attached {
            return;
        }
        self.attached = false;
        self.outages += 1;
        self.absence = Some(Absence {
            since: self.clock.now(),
            warned_at: None,
        });
    }

    /// The link to the daemon is back: what was held is sent in order, a
    /// warning given is withdrawn, and a restart the grace declined is made.
    pub fn restored(&mut self) {
        if self.attached {
            return;
        }
        self.attached = true;
        let absence = self.absence.take();
        while let Some(fact) = self.held.pop_front() {
            self.link.send(Up::Fact(fact));
        }
        self.link.send(Up::Flushed);
        let warned = absence.is_some_and(|absence| absence.warned_at.is_some());
        if warned && self.phase == Phase::Running && !self.intended {
            // The engine is told once the daemon records, at the re-attach,
            // that it is back (`withdraw_warning`): a withdrawal is an input
            // to the model like any other.
            self.withdrawal_owed = Some(self.outages);
        }
        if let Phase::Declined { exit } = self.phase.clone() {
            self.crashed(exit, Duration::ZERO);
        }
    }

    /// The clock moved: act on whatever is due.
    pub fn tick(&mut self) {
        let now = self.clock.now();
        if let Phase::Restarting { due, exit } = self.phase.clone() {
            if now >= due {
                self.restart(exit);
            }
        }
        if let Some(absence) = self.absence {
            self.outage_tick(absence, now);
        }
    }

    /// The grant this runner applies to its agent's tools.
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// The engine has ended for good: the runner may exit.
    pub fn ended(&self) -> bool {
        self.phase == Phase::Ended
    }

    fn emit(&mut self, fact: Fact) {
        if self.attached {
            self.link.send(Up::Fact(fact));
        } else {
            self.held.push_back(fact);
        }
    }

    fn end_for_good(&mut self, cause: Cause, act: fn(&mut E)) -> Applied {
        if self.applied.contains(&cause) || self.phase == Phase::Ended {
            return Applied::NotApplicable;
        }
        self.applied.insert(cause);
        self.intended = true;
        match self.phase.clone() {
            Phase::Running => act(&mut self.engine),
            Phase::Restarting { exit, .. } | Phase::Declined { exit } => self.ended_with(exit),
            Phase::Unstarted | Phase::Ended => self.phase = Phase::Ended,
        }
        Applied::Done
    }

    fn turn_ended(&mut self, message_ids: Vec<String>, outcome: run_ports::TurnOutcome) {
        self.turn_open = false;
        self.emit(Fact::TurnEnded {
            message_ids,
            outcome,
        });
        if self.context.one_turn && !self.intended {
            self.intended = true;
            self.engine.close_input();
        }
    }

    fn exited(&mut self, exit: Exit) {
        self.lose_engine_held();
        let turn_was_open = std::mem::take(&mut self.turn_open);
        let human_quit = self.context.face == Face::UserFacing
            && exit.code == Some(0)
            && exit.signal.is_none()
            && !turn_was_open;
        if self.intended || human_quit || self.context.restart.mode == RestartMode::Never {
            self.ended_with(exit);
        } else if self.warned() {
            self.phase = Phase::Declined { exit };
        } else {
            let backoff = self.backoff();
            self.crashed(exit, backoff);
        }
    }

    /// What the exiting engine only held was never handed over: each cause's
    /// messages are recorded unhanded.
    fn lose_engine_held(&mut self) {
        let mut lost: Vec<(Cause, Vec<String>)> = Vec::new();
        for (cause, id) in std::mem::take(&mut self.engine_held) {
            match lost.iter_mut().find(|(at, _)| *at == cause) {
                Some((_, ids)) => ids.push(id),
                None => lost.push((cause, vec![id])),
            }
        }
        if lost.is_empty() {
            return;
        }
        let ordinal = self.held_losses;
        self.held_losses += 1;
        for (cause, message_ids) in lost {
            self.emit(Fact::HeldLost {
                cause,
                message_ids,
                ordinal,
            });
        }
    }

    /// A crash: restarted after `wait` if the budget allows, else the end.
    fn crashed(&mut self, exit: Exit, wait: Duration) {
        let now = self.clock.now();
        let window = self.context.restart.window;
        self.restarts.retain(|at| now.saturating_sub(*at) < window);
        let made = u32::try_from(self.restarts.len()).unwrap_or(u32::MAX);
        if made >= self.context.restart.max {
            self.emit(Fact::AgentCrashLoop { k: made, window });
            self.ended_with(exit);
        } else if wait.is_zero() {
            self.restart(exit);
        } else {
            self.phase = Phase::Restarting {
                due: now + wait,
                exit,
            };
        }
    }

    /// The wait before the next restart: the first backoff, doubled for each
    /// restart already made in the window, up to the most.
    fn backoff(&self) -> Duration {
        let policy = &self.context.restart;
        let doublings = u32::try_from(self.restarts.len()).unwrap_or(u32::MAX);
        policy
            .backoff_first
            .checked_mul(2u32.saturating_pow(doublings))
            .unwrap_or(policy.backoff_max)
            .min(policy.backoff_max)
    }

    fn restart(&mut self, exit: Exit) {
        if self.warned() {
            self.phase = Phase::Declined { exit };
            return;
        }
        let resume = self.native_id.clone();
        match self.engine.start(&self.context.launch, resume.as_deref()) {
            Ok(pid) => {
                self.restarts.push(self.clock.now());
                let k = u32::try_from(self.restarts.len()).unwrap_or(u32::MAX);
                self.phase = Phase::Running;
                self.emit(Fact::AgentRestarted {
                    k,
                    exit,
                    pid,
                    native_id: resume,
                });
            }
            Err(error) => self.unstartable(error),
        }
    }

    fn unstartable(&mut self, error: ChildError) {
        self.emit(Fact::LaunchFailed { error });
        self.phase = Phase::Ended;
    }

    fn ended_with(&mut self, exit: Exit) {
        let detail = std::mem::take(&mut self.exit_detail);
        self.emit(Fact::RunExited { exit, detail });
        self.phase = Phase::Ended;
    }

    fn warned(&self) -> bool {
        self.absence
            .is_some_and(|absence| absence.warned_at.is_some())
    }

    fn outage_tick(&mut self, absence: Absence, now: Duration) {
        let outage = self.context.outage;
        match absence.warned_at {
            None if now >= absence.since + outage.notice_after => self.warn(absence, now),
            Some(warned_at) if now >= warned_at + outage.grace => self.grace_ended(),
            _ => {}
        }
    }

    fn warn(&mut self, absence: Absence, now: Duration) {
        self.absence = Some(Absence {
            warned_at: Some(now),
            ..absence
        });
        if self.phase == Phase::Running && !self.intended {
            // Spent by the warning: a second outage of this attach warns
            // nobody, and only its grace runs.
            if let Some(grant) = self.warn_grant.take() {
                let context = &self.context;
                let message =
                    warning::grace(self.outages, context.outage.grace, &context.resume_note);
                let _ = self.engine.warn(&grant, &message);
                self.emit(Fact::GraceWarned);
            }
        }
    }

    fn grace_ended(&mut self) {
        match self.phase.clone() {
            Phase::Running if !self.intended => {
                self.intended = true;
                self.engine.kill();
                self.emit(Fact::AgentKilled {
                    why: Killed::GraceEnded,
                });
            }
            Phase::Restarting { exit, .. } | Phase::Declined { exit } => self.ended_with(exit),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "runner.test.rs"]
mod tests;
