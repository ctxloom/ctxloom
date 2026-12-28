//! What the facts of a run decide. What a run reports counts only while it is the seat's present run, and only
//! once: a report that is late, doubled or for another run records nothing, so the state stays what the first
//! one made it. The moment of a fact is the sender's (`at`); the aggregate reads no clock.

use angzarr_embedded::Timestamp;
use seat_rules::{follows, run_number, Cut, Follow, MessageId, Next, SeatKind};

use crate::convert::{at_of, ids, signed, stamp};
use crate::default_seat::{DefaultSeat, Due};
use crate::domain::*;
use crate::words::Ending;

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
    GivenUp(SeatGivenUp),
    Closed(SeatClosed),
    AskClosed(AskEnded),
    Wished(RunWished),
}

/// The end of a run as its two facts say it: the same events, in the type of each fact.
macro_rules! tally {
    ($emits:ty) => {
        impl From<Vec<Said>> for $emits {
            fn from(said: Vec<Said>) -> Self {
                said.into_iter()
                    .fold(<$emits>::none(), |all, one| match one {
                        Said::Ended(e) => all.and(e),
                        Said::Restart(e) => all.and(e),
                        Said::GiveUp(e) => all.and(e),
                        Said::GivenUp(e) => all.and(e),
                        Said::Closed(e) => all.and(e),
                        Said::AskClosed(e) => all.and(e),
                        Said::Wished(e) => all.and(e),
                    })
            }
        }
    };
}
tally!(RecordRunEndedEmits);
tally!(RecordRunnerGoneEmits);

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

impl DefaultSeat {
    /// The record of the worktree that closing the seat leaves to its reactor.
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
        // A person's seat, a hand-over of a run before the one that lives, told late: nobody is to give it again without her.
        let earlier = run_number(&self.name, &fact.run).is_some_and(|n| n <= self.runs);
        if !earlier || self.kind != Some(Kind::Terminal) {
            return RecordHandedOverEmits::none();
        }
        let id = MessageId::from(fact.message.as_str());
        let given_twice = match (
            self.mail.waiting().contains(&id),
            self.handed_by.get(&fact.message),
        ) {
            (true, _) => false,
            (false, Some(other)) if *other != fact.run => true,
            _ => return RecordHandedOverEmits::none(),
        };
        MessageMaybeLost {
            run: fact.run.clone(),
            message: fact.message.clone(),
            given_twice,
        }
        .into()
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
    /// its dead predecessor could not: any run of this seat counts, the number in its id says so.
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
            (false, Ending::RecordDamaged) => Cause::RecordDamaged,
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
        let maybe_lost = match (cause, child || kind == Kind::OneOff) {
            (Cause::OnPurpose | Cause::RecordDamaged | Cause::OldAgentRuns, _) | (_, true) => {
                Vec::new()
            }
            (_, false) => ids(&unanswered),
        };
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
        let seat_kind = match kind {
            Kind::Child => SeatKind::Child,
            Kind::OneOff => SeatKind::OneOff,
            _ => SeatKind::Person,
        };
        // A run whose record is damaged, or whose seat has an old agent that cannot be ended, is not started again at once, clear or not:
        // the clear is done all the same, for the seat's conversation is forgotten (a try resumes none).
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
            _ => said.extend(self.after(follows(seat_kind, cut, busy), end.at)),
        }
        if self.closing {
            said.push(Said::Closed(SeatClosed {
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
                    Next::GiveUp { at } if at_of(now) >= at => Said::GivenUp(SeatGivenUp {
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

    /// An alarm says only that its time came. [inferred] The run that a restart wishes is named by the seat as any other
    /// is, since an alarm brings no id of its own. It counts when the seat still waits for exactly that, by name and
    /// by instant: a stop, a resume or a later crash can have crossed it.
    pub(crate) fn decide_alarm(&self, fact: &RecordAlarm, ctx: &Context) -> SeatRecordAlarmEmits {
        let none = SeatRecordAlarmEmits::none;
        match (fact.alarm_id.as_str(), &self.due, &self.stop_by) {
            (RESTART, Some(Due::Restart { at }), _)
                if *at == fact.at && !self.stopped && !self.shut() =>
            {
                SeatRecordAlarmEmits::from(RunWished {
                    run: self.next_run(),
                    why: Wish::Restart,
                    resume: self.conversation.clone(),
                    again: ids(&self.again),
                    since: ctx.recorded_at(),
                    cut: ids(&self.cut),
                })
            }
            (GIVE_UP, Some(Due::GiveUp { at }), _) if *at == fact.at => {
                SeatRecordAlarmEmits::from(SeatGivenUp {
                    after: signed(self.patience.give_up_after),
                    tries: self.streak.tries,
                })
            }
            (STOP, _, Some((run, at))) if *at == fact.at && self.lives(run) => {
                SeatRecordAlarmEmits::from(StopOverdue { run: run.clone() })
            }
            (crate::titles::TITLE_RETRY, _, _) => match self.decide_title_retry(fact.at) {
                Some(wanted) => SeatRecordAlarmEmits::from(wanted),
                None => none(),
            },
            _ => none(),
        }
    }
}
