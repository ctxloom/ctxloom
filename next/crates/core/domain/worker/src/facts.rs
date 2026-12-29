//! What the facts of a run decide. What a run reports counts only while it is the worker's present run, and only
//! once: a report that is late, doubled or for another run records nothing, so the state stays what the first
//! one made it. The moment of a fact is the sender's (`at`); the aggregate reads no clock.

use angzarr_embedded::Timestamp;
use worker_rules::{follows, run_number, Cut, Follow, MessageId, Next, WorkerKind};

use crate::convert::{at_of, ids, signed, stamp};
use crate::default_worker::{DefaultWorker, Due};
use crate::domain::*;
use words::domain::Ending;

/// The alarm that says a restart that was due has come.
pub const RESTART: &str = "restart";
/// The alarm that says the time of giving up has come.
pub const GIVE_UP: &str = "give-up";
/// The alarm that says a stop was not confirmed in time.
pub const STOP: &str = "stop";

/// What the end of a run records, in order.
pub(crate) enum Said {
    Ended(RunEnded),
    Restart(RestartDue),
    GiveUp(GiveUpDue),
    GivenUp(WorkerGivenUp),
    Closed(WorkerClosed),
    AskClosed(AskEnded),
    Wished(RunWished),
}

/// The end of a run as its two facts say it (`RecordRunnerGoneEmits` is the same type): each thing said is one event of the answer.
impl From<Said> for RecordRunEndedEmits {
    fn from(said: Said) -> Self {
        match said {
            Said::Ended(e) => e.into(),
            Said::Restart(e) => e.into(),
            Said::GiveUp(e) => e.into(),
            Said::GivenUp(e) => e.into(),
            Said::Closed(e) => e.into(),
            Said::AskClosed(e) => e.into(),
            Said::Wished(e) => e.into(),
        }
    }
}

/// How a run ended, as the one who saw it says.
struct End<'a> {
    run: &'a str,
    ending: Ending,
    code: i32,
    signal: i32,
    at: Timestamp,
    limit_until: Option<Timestamp>,
    detail: &'a str,
}

impl DefaultWorker {
    /// The record of the worktree that closing the worker leaves to its reactor.
    pub(crate) fn worktree_record(&self) -> Worktree {
        self.worktree.clone().unwrap_or_else(|| Worktree {
            record: WorktreeRecord::Without(Without {
                why: Why::Terminal,
                folder: String::new(),
            }),
        })
    }

    fn lives(&self, run: &str) -> bool {
        self.live().is_some_and(|live| live.id == run)
    }

    /// A start that goes on without something: told once for the run that lives, which is the one it is about.
    pub(crate) fn decide_start_noted(&self, fact: &RecordStartNoted) -> RecordStartNotedEmits {
        match self.lives(&fact.run) && !fact.text.is_empty() {
            true => StartNoted {
                run: fact.run.clone(),
                text: fact.text.clone(),
            }
            .into(),
            false => RecordStartNotedEmits::none(),
        }
    }

    pub(crate) fn decide_connected(
        &self,
        fact: &RecordRunnerConnected,
    ) -> RecordRunnerConnectedEmits {
        match self.live() {
            Some(live) if live.id == fact.run && !live.connected => RunnerConnected {
                run: fact.run.clone(),
                protocol: fact.protocol,
                pid: fact.pid,
                at: fact.at,
            }
            .into(),
            _ => RecordRunnerConnectedEmits::none(),
        }
    }

    /// The conversation of the present run, when it is another than the one that stands: the first, or one after a clear.
    pub(crate) fn decide_agent_started(
        &self,
        fact: &RecordAgentStarted,
    ) -> RecordAgentStartedEmits {
        match self.lives(&fact.run)
            && self.clearing.as_deref() != Some(fact.run.as_str())
            && !fact.conversation.is_empty()
            && fact.conversation != self.conversation
        {
            true => AgentStarted {
                run: fact.run.clone(),
                conversation: fact.conversation.clone(),
            }
            .into(),
            false => RecordAgentStartedEmits::none(),
        }
    }

    pub(crate) fn decide_handed_over(&self, fact: &RecordHandedOver) -> RecordHandedOverEmits {
        let mut mail = self.mail.clone();
        if self.lives(&fact.run) {
            return match mail.given(&MessageId::from(fact.message.as_str())) {
                true => HandedOver {
                    run: fact.run.clone(),
                    message: fact.message.clone(),
                }
                .into(),
                false => RecordHandedOverEmits::none(),
            };
        }
        // A hand-over of a run before the one that lives, told late, changes nothing: what waits is asked of the conversation by the
        // run that has it (a person's worker's too), and given again when it does not hold it.
        RecordHandedOverEmits::none()
    }

    /// The run has taken the stop that was wished of it: once, and only while that stop is waited for (its run lives, and the force is not
    /// yet due). What comes after the run's end or the force is of no use to anybody, and records nothing.
    pub(crate) fn decide_stop_taken(&self, fact: &RecordStopTaken) -> RecordStopTakenEmits {
        let wished = self
            .stop_by
            .as_ref()
            .is_some_and(|(run, _)| *run == fact.run);
        match wished && self.lives(&fact.run) && self.stop_taken.as_deref() != Some(&fact.run) {
            true => StopTaken {
                run: fact.run.clone(),
                at: fact.at,
            }
            .into(),
            false => RecordStopTakenEmits::none(),
        }
    }

    /// The run has taken the clear that was wished of it: once, for the run whose clear is waited for.
    pub(crate) fn decide_clear_taken(&self, fact: &RecordClearTaken) -> RecordClearTakenEmits {
        let wished = self.clearing.as_deref() == Some(fact.run.as_str());
        match wished && self.lives(&fact.run) && self.clear_taken.as_deref() != Some(&fact.run) {
            true => ClearTaken {
                run: fact.run.clone(),
                at: fact.at,
            }
            .into(),
            false => RecordClearTakenEmits::none(),
        }
    }

    /// The run's program waits out a usage limit: told for the run that lives, and for no other.
    pub(crate) fn decide_limit_waiting(
        &self,
        fact: &RecordLimitWaiting,
    ) -> RecordLimitWaitingEmits {
        match self.lives(&fact.run) {
            true => LimitWaiting {
                run: fact.run.clone(),
                until: fact.until,
            }
            .into(),
            false => RecordLimitWaitingEmits::none(),
        }
    }

    /// A turn that finished is the daemon's copy, also when its run's end came first and when a later runner sends what
    /// its dead predecessor could not: any run of this worker counts, the number in its id says so.
    pub(crate) fn decide_turn_done(&self, fact: &RecordTurnDone) -> RecordTurnDoneEmits {
        match run_number(&self.name, &fact.run).is_some_and(|n| n <= self.runs) {
            true => TurnDone {
                run: fact.run.clone(),
                messages: fact.messages.clone(),
                how: fact.how,
                text: fact.text.clone(),
                turn: fact.turn,
                pieces: fact.pieces,
            }
            .into(),
            false => RecordTurnDoneEmits::none(),
        }
    }

    pub(crate) fn decide_run_ended(&self, fact: &RecordRunEnded) -> Vec<Said> {
        let epoch = Timestamp::UNIX_EPOCH;
        self.ends(&End {
            run: &fact.run,
            ending: fact.ending,
            code: fact.code,
            signal: fact.signal,
            at: fact.at,
            limit_until: (fact.limit_until != epoch).then_some(fact.limit_until),
            detail: &fact.detail,
        })
    }

    /// A runner that is gone and reported no end is an end like any other, as a loss; its own end, if it ever
    /// comes, is late.
    pub(crate) fn decide_runner_gone(&self, fact: &RecordRunnerGone) -> Vec<Said> {
        self.ends(&End {
            run: &fact.run,
            ending: Ending::Lost,
            code: 0,
            signal: 0,
            at: fact.at,
            limit_until: None,
            detail: "",
        })
    }

    /// A crash is any end that nobody asked for, whatever its code. [inferred] A child that ended with a message still
    /// waiting was cut off as much as one in a turn, so it is started again after the wait and not at once, which
    /// keeps an agent that exits as it starts from being started without end.
    fn ends(&self, end: &End<'_>) -> Vec<Said> {
        let (Some(kind), true) = (self.kind, self.lives(end.run)) else {
            return Vec::new();
        };
        let clearing = self.clearing.as_deref() == Some(end.run);
        let cleared = clearing && end.ending == Ending::Cleared;
        let cause = match (self.stopped || end.ending == Ending::Stopped, end.ending) {
            (true, _) => Cause::OnPurpose,
            (false, _) if cleared => Cause::Cleared,
            (false, Ending::Limit) => Cause::Limit,
            (false, Ending::RecordDamaged | Ending::GuardLost | Ending::StartRefused) => {
                Cause::RecordDamaged
            }
            (false, Ending::Upgrade) => Cause::Upgrade,
            (false, Ending::OldAgentRuns) => Cause::OldAgentRuns,
            (false, _) => Cause::Crash,
        };
        let unanswered = self.mail.unanswered();
        let child = kind == Kind::Child;
        // A child that ended with a message still waiting for it was cut off as much as one in a turn.
        let busy = !unanswered.is_empty() || (child && !self.mail.waiting().is_empty());
        let cut = match cause {
            Cause::OnPurpose => Cut::OnPurpose,
            Cause::Limit => Cut::Limit {
                until: end.limit_until.map(at_of),
            },
            Cause::RecordDamaged => Cut::RecordDamaged,
            Cause::Upgrade => Cut::Upgrade { at: at_of(end.at) },
            // The next try is a longest wait from now: the old agent is looked for again then, and not at each short wait.
            Cause::OldAgentRuns => Cut::OldAgentRuns {
                at: at_of(end.at)
                    .checked_add(self.patience.longest)
                    .unwrap_or_else(|| at_of(end.at)),
            },
            _ => Cut::Crash,
        };
        // Nothing is "perhaps lost" any more, for any worker: what the next run's conversation does not hold is given again, and what it
        // holds is not (the adapter is asked; where it cannot say, the message is given).
        let maybe_lost: Vec<String> = Vec::new();
        // A runner that is ended because it did not confirm a stop has not lost its run: the run was stopped.
        let ending = match (end.ending, self.stopped) {
            (Ending::Lost, true) => Ending::Stopped,
            (ending, _) => ending,
        };
        let mut said = vec![Said::Ended(RunEnded {
            run: end.run.to_string(),
            ending,
            code: end.code,
            signal: end.signal,
            at: end.at,
            cause,
            maybe_lost,
            detail: end.detail.to_string(),
        })];
        // The asks of a run that is over have nobody to hear an answer: their entries end with it.
        said.extend(
            self.close_asks_of(end.run, end.at)
                .into_iter()
                .map(Said::AskClosed),
        );
        let worker_kind = match kind {
            Kind::Child => WorkerKind::Child,
            Kind::OneOff => WorkerKind::OneOff,
            _ => WorkerKind::Person,
        };
        // A run whose record is damaged, or whose worker has an old agent that cannot be ended, is not started again at once, clear or not:
        // the clear is done all the same, for the worker's conversation is forgotten (a try resumes none).
        let at_once = !matches!(
            cause,
            Cause::OnPurpose | Cause::RecordDamaged | Cause::OldAgentRuns
        );
        match (clearing && at_once, self.closing) {
            // The next conversation begins at once, empty; what waited goes into it. A run that was lost on its way to the clear
            // (its end is no clear) has the clear done all the same: what it was given and did not answer goes again, as a retry.
            (true, false) => said.push(Said::Wished(RunWished {
                run: self.next_run(),
                why: Wish::Cleared,
                resume: String::new(),
                again: match (cleared, child) {
                    (false, true) => ids(&self.mail.clone().crashed()),
                    _ => Vec::new(),
                },
                since: end.at,
                cut: Vec::new(),
            })),
            _ => said.extend(self.after(follows(worker_kind, cut, busy), end.at)),
        }
        if self.closing {
            said.push(Said::Closed(WorkerClosed {
                call: String::new(),
                family: String::new(),
                worktree: self.worktree_record(),
            }));
        }
        said
    }

    /// What is due after an end: the next try after its wait, or giving up.
    fn after(&self, follow: Follow, now: Timestamp) -> Option<Said> {
        match follow {
            Follow::RestartAt(at) => Some(Said::Restart(RestartDue {
                at: stamp(at),
                tries: self.streak.tries,
            })),
            Follow::Restart => {
                let tries = self.streak.tries + 1;
                let first = at_of(self.streak.first.unwrap_or(now));
                Some(match self.patience.after(first, tries, at_of(now)) {
                    Next::TryAt(at) => Said::Restart(RestartDue {
                        at: stamp(at),
                        tries,
                    }),
                    Next::GiveUp { at } if at_of(now) >= at => Said::GivenUp(WorkerGivenUp {
                        after: signed(self.patience.give_up_after),
                        tries,
                    }),
                    Next::GiveUp { at } => Said::GiveUp(GiveUpDue {
                        at: stamp(at),
                        tries,
                    }),
                })
            }
            Follow::WaitForMessage | Follow::AskPerson | Follow::Nothing => None,
        }
    }

    /// An alarm says only that its time came. [inferred] The run that a restart wishes is named by the worker as any other
    /// is, since an alarm brings no id of its own. It counts when the worker still waits for exactly that, by name and
    /// by instant: a stop, a resume or a later crash can have crossed it.
    pub(crate) fn decide_alarm(&self, fact: &RecordAlarm, ctx: &Context) -> WorkerRecordAlarmEmits {
        let none = WorkerRecordAlarmEmits::none;
        match (fact.alarm_id.as_str(), &self.due, &self.stop_by) {
            (RESTART, Some(Due::Restart { at }), _)
                if *at == fact.at && !self.stopped && !self.shut() =>
            {
                WorkerRecordAlarmEmits::from(RunWished {
                    run: self.next_run(),
                    why: Wish::Restart,
                    resume: self.conversation.clone(),
                    again: ids(&self.again),
                    since: ctx.recorded_at(),
                    cut: ids(&self.cut),
                })
            }
            (GIVE_UP, Some(Due::GiveUp { at }), _) if *at == fact.at => {
                WorkerRecordAlarmEmits::from(WorkerGivenUp {
                    after: signed(self.patience.give_up_after),
                    tries: self.streak.tries,
                })
            }
            (STOP, _, Some((run, at))) if *at == fact.at && self.lives(run) => {
                WorkerRecordAlarmEmits::from(StopOverdue { run: run.clone() })
            }
            (crate::titles::TITLE_RETRY, _, _) => match self.decide_title_retry(fact.at) {
                Some(wanted) => WorkerRecordAlarmEmits::from(wanted),
                None => none(),
            },
            _ => none(),
        }
    }
}
