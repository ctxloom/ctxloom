//! What the commands decide. Whatever a decision needs beyond the stream comes in the command: the settings'
//! times, what the role's file says, and who sends, which the daemon sets from the connection.

use angzarr_embedded::markup::Failed;
use seat_rules::{check_name, run_id, wakes_stopped, Accepted, MessageId, Sender};

use crate::convert::{ids, patience_of, rule_way, times_of};
use crate::default_seat::{DefaultSeat, Live};
use crate::domain::*;
use crate::words::Text;

/// The setting that lets a role with its prompts off run on the host; a refusal names it.
pub const PROMPTS_OFF_SETTING: &str = "allow_prompts_off_on_host";

const CONTAINER: &str = "container";

fn refuse<R: From<E>, E>(refusal: E) -> Failed<R> {
    Failed::from(R::from(refusal))
}

/// Whether a child's worktree record says something true of it, and a seat of a person's says where it works.
fn worktree_fits(kind: Kind, worktree: &Worktree) -> bool {
    match (kind, &worktree.record) {
        (Kind::Child, WorktreeRecord::Made(_)) => true,
        (Kind::Child, WorktreeRecord::Without(w)) => w.why != Why::Terminal,
        (Kind::Terminal | Kind::OneOff, WorktreeRecord::Without(w)) => w.why == Why::Terminal,
        (Kind::Terminal | Kind::OneOff, WorktreeRecord::Made(_)) => false,
    }
}

impl DefaultSeat {
    pub(crate) fn live(&self) -> Option<&Live> {
        self.run.as_ref().filter(|run| !run.ended)
    }

    pub(crate) fn shut(&self) -> bool {
        self.closed || self.closing
    }

    /// Whether `caller` has no seat of this name to deal with: none was opened, or it is a one-off request, which is no seat to a
    /// person or an agent (to the daemon it is, so that all agents can be stopped). The one place that says it; `None` for a
    /// command that has no caller (a resume: a person's).
    fn unknown_to(&self, caller: Option<&Caller>) -> bool {
        !self.opened
            || (self.kind == Some(Kind::OneOff)
                && caller.is_none_or(|c| c.origin != Origin::Daemon))
    }

    /// Who is writing, as this seat sees them: its person, its own orchestrator, or anybody else.
    fn sender(&self, caller: &Caller) -> Sender {
        match caller.origin {
            Origin::Person | Origin::Daemon => Sender::Person,
            Origin::Agent if !caller.seat.is_empty() && caller.seat == self.orchestrator => {
                Sender::Orchestrator
            }
            Origin::Agent => Sender::Other,
        }
    }

    /// Whether this caller may stop and close the seat: a person, or the orchestrator of a child, never another.
    fn may_end(&self, caller: &Caller) -> Result<(), NotYourChild> {
        match self.sender(caller) {
            Sender::Person | Sender::Orchestrator => Ok(()),
            Sender::Other => Err(NotYourChild {
                seat: self.name.clone(),
                orchestrator: self.orchestrator.clone(),
                caller: caller.seat.clone(),
            }),
        }
    }

    /// Who asked for a stop, as the record says it: empty for the person, the seat's name for its orchestrator.
    fn who_stops(&self, caller: &Caller) -> String {
        match caller.origin {
            Origin::Person | Origin::Daemon => String::new(),
            Origin::Agent => caller.seat.clone(),
        }
    }

    /// The id of the next run, which the seat names itself: its name and the number of the run, whoever wishes it.
    pub(crate) fn next_run(&self) -> String {
        run_id(&self.name, self.runs + 1)
    }

    fn run_wished(&self, ctx: &Context, why: Wish) -> RunWished {
        RunWished {
            run: self.next_run(),
            why,
            resume: self.conversation.clone(),
            again: ids(&self.again),
            since: ctx.recorded_at(),
        }
    }

    /// The times of a command, when they are given and are not the ones that stand. [inferred] The seat has no setting to
    /// read, and a fact from a runner cannot carry one, so each command of the daemon brings the times as they are set,
    /// and the seat keeps the last; a zero time of giving up is "not given".
    fn times_changed(&self, times: &Times) -> Option<TimesSet> {
        patience_of(times)
            .filter(|new| *new != self.patience)
            .map(|new| TimesSet {
                times: times_of(&new),
            })
    }

    pub(crate) fn decide_open(
        &self,
        cmd: &OpenSeat,
        ctx: &Context,
    ) -> Result<OpenSeatEmits<Self>, Failed<OpenSeatRefuses>> {
        let role = cmd.loadout.role.clone();
        if self.opened {
            return Err(refuse(NameTaken {
                name: cmd.name.clone(),
            }));
        }
        if check_name(&cmd.name).is_err() {
            return Err(refuse(BadName {
                name: cmd.name.clone(),
            }));
        }
        if !cmd.role_found {
            return Err(refuse(NoSuchRole { role }));
        }
        if cmd.loadout.place == CONTAINER {
            return Err(refuse(NoContainer { role }));
        }
        let prompts_off = !cmd.loadout.prompts_on;
        if prompts_off && !cmd.prompts_off_allowed {
            return Err(refuse(PromptsOff {
                role,
                setting: PROMPTS_OFF_SETTING.to_string(),
            }));
        }
        if cmd.kind == Kind::Child && cmd.orchestrator.is_empty() {
            return Err(refuse(NoOrchestrator {
                name: cmd.name.clone(),
            }));
        }
        if !worktree_fits(cmd.kind, &cmd.worktree) {
            return Err(refuse(NoWorktree {
                name: cmd.name.clone(),
            }));
        }
        let opened = SeatOpened {
            name: cmd.name.clone(),
            kind: cmd.kind,
            orchestrator: cmd.orchestrator.clone(),
            loadout: cmd.loadout.clone(),
            title: cmd.title.clone(),
            worktree: cmd.worktree.clone(),
            prompts_off_on_host: prompts_off,
            times: cmd.times.clone(),
        };
        let mut emits = OpenSeatEmits::from(opened);
        if !cmd.task.id.is_empty() {
            emits = emits.and(MessageAccepted {
                text: cmd.task.clone(),
                run: String::new(),
            });
            // A one-off request has no seat of its own to title.
            if cmd.kind != Kind::OneOff {
                emits = emits.and(TitleWanted {
                    key: 0,
                    text: cmd.task.text.clone(),
                });
            }
        }
        let wished = RunWished {
            run: run_id(&cmd.name, 1),
            why: Wish::Opened,
            resume: String::new(),
            again: Vec::new(),
            since: ctx.recorded_at(),
        };
        Ok(emits.and(wished))
    }

    pub(crate) fn decide_resume(
        &self,
        cmd: &ResumeSeat,
        ctx: &Context,
    ) -> Result<ResumeSeatEmits<Self>, Failed<ResumeSeatRefuses>> {
        if self.unknown_to(None) {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        if let (Some(live), Some(kind)) = (self.live(), self.kind) {
            return Err(refuse(SeatInUse {
                seat: self.name.clone(),
                since: live.since,
                kind,
                orchestrator: self.orchestrator.clone(),
            }));
        }
        let wished = self.run_wished(ctx, Wish::Resumed);
        Ok(match self.times_changed(&cmd.times) {
            Some(set) => ResumeSeatEmits::from(set).and(wished),
            None => wished.into(),
        })
    }

    /// Whether a message that comes for a seat with no run starts one. [inferred] A message that comes while a run is
    /// being stopped, and one that comes while a restart is due, only waits. A child that waits for its next message
    /// does; a restart that is due, or a run that is being stopped, is not hurried; what was stopped or given up
    /// starts for its person and its orchestrator only; a seat of a person has no terminal to start on.
    fn starts_for(&self, sender: Sender) -> bool {
        let Some(kind) = self.kind else { return false };
        if kind != Kind::Child || self.due.is_some() {
            return false;
        }
        match self.stopped || self.given_up {
            true => wakes_stopped(seat_rules::SeatKind::Child, sender),
            false => true,
        }
    }

    pub(crate) fn decide_send(
        &self,
        cmd: &SendToSeat,
        ctx: &Context,
    ) -> Result<SendToSeatEmits<Self>, Failed<SendToSeatRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        let Text { id, way, .. } = &cmd.text;
        let mut mail = self.mail.clone();
        if mail.accept(MessageId::from(id.as_str()), rule_way(*way), false) == Accepted::Known {
            return Ok(SendToSeatEmits::none());
        }
        let mut emits = SendToSeatEmits::none();
        if let Some(set) = self.times_changed(&cmd.times) {
            emits = emits.and(set);
        }
        // Posted to the run that lives, unless it is being stopped: what it was sent then waits for the next run.
        let posted = match self.live() {
            Some(live) if !self.stopped && self.clearing.is_none() => live.id.clone(),
            _ => String::new(),
        };
        emits = emits.and(MessageAccepted {
            text: cmd.text.clone(),
            run: posted,
        });
        // The first message of a conversation is what its title is made of, asked for once for the conversation.
        if !self.title_asked.contains(&self.cleared) && self.kind != Some(Kind::OneOff) {
            emits = emits.and(TitleWanted {
                key: self.cleared,
                text: cmd.text.text.clone(),
            });
        }
        if self.live().is_none() && self.starts_for(self.sender(&cmd.caller)) {
            emits = emits.and(self.run_wished(ctx, Wish::Message));
        }
        Ok(emits)
    }

    /// The title that the model made, taken once for the conversation it was asked for, while that is the present one, and not when
    /// the person has set one by hand.
    pub(crate) fn decide_title(&self, fact: &RecordTitle) -> RecordTitleEmits {
        let fits = fact.key == self.cleared
            && self.title_asked.contains(&fact.key)
            && !self.title_over.contains(&fact.key)
            && self.title_by_hand != Some(fact.key);
        match (fits, seat_rules::title_made_of(&fact.title)) {
            (true, Some(title)) => TitleSet {
                key: fact.key,
                title,
                by_hand: false,
            }
            .into(),
            _ => RecordTitleEmits::none(),
        }
    }

    /// A call that came to no title ends the asking for its conversation, once; the seat goes without a title of its own making.
    pub(crate) fn decide_title_failed(&self, fact: &RecordTitleFailed) -> RecordTitleFailedEmits {
        match self.title_asked.contains(&fact.key) && !self.title_over.contains(&fact.key) {
            true => TitleFailed {
                key: fact.key,
                why: fact.why.chars().take(200).collect(),
            }
            .into(),
            false => RecordTitleFailedEmits::none(),
        }
    }

    /// The person's own title, for the present conversation: it stays until the next clear.
    pub(crate) fn decide_retitle(
        &self,
        cmd: &RetitleSeat,
    ) -> Result<RetitleSeatEmits<Self>, Failed<RetitleSeatRefuses>> {
        if !self.opened {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        if cmd.caller.origin != Origin::Person {
            return Err(refuse(NotThePerson {
                call: self.name.clone(),
            }));
        }
        Ok(match seat_rules::title_made_of(&cmd.title) {
            Some(title) => TitleSet {
                key: self.cleared,
                title,
                by_hand: true,
            }
            .into(),
            None => RetitleSeatEmits::none(),
        })
    }

    /// A clear: the conversation is forgotten at once, and the run that lives ends as cleared when its turn has ended. A stop
    /// that is under way wins over the run's end, but not over the forgetting. [inferred] A seat of a person is cleared by typing.
    pub(crate) fn decide_clear(
        &self,
        cmd: &ClearSeat,
    ) -> Result<ClearSeatEmits<Self>, Failed<ClearSeatRefuses>> {
        if !self.opened {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<ClearSeatRefuses, _>)?;
        if matches!(self.kind, Some(Kind::Terminal | Kind::OneOff)) {
            return Err(refuse(NotClearable {
                seat: self.name.clone(),
            }));
        }
        let run = match self.live() {
            Some(live) if !self.stopped && self.clearing.is_none() => live.id.clone(),
            _ => String::new(),
        };
        if run.is_empty() && self.conversation.is_empty() {
            return Ok(ClearSeatEmits::none());
        }
        Ok(ClearWished {
            run,
            by: self.who_stops(&cmd.caller),
        }
        .into())
    }

    fn already_stopped(&self) -> bool {
        self.stopped && self.due.is_none()
    }

    pub(crate) fn decide_stop(
        &self,
        cmd: &StopSeat,
    ) -> Result<StopSeatEmits<Self>, Failed<StopSeatRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.closed {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<StopSeatRefuses, _>)?;
        let mut emits = StopSeatEmits::none();
        if let (Some(live), false) = (self.live(), self.stopped) {
            emits = emits.and(StopWished {
                run: live.id.clone(),
                stop_by: cmd.stop_by,
                by: self.who_stops(&cmd.caller),
            });
        }
        if !self.already_stopped() {
            emits = emits.and(SeatStopped {});
        }
        Ok(emits)
    }

    pub(crate) fn decide_close(
        &self,
        cmd: &CloseSeat,
    ) -> Result<CloseSeatEmits<Self>, Failed<CloseSeatRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchSeat {
                seat: self.name.clone(),
            }));
        }
        if self.closed {
            return Err(refuse(IsClosed {
                seat: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<CloseSeatRefuses, _>)?;
        if self.shut() {
            return Ok(CloseSeatEmits::none());
        }
        let mut emits = CloseSeatEmits::none();
        if let (Some(live), false) = (self.live(), self.stopped) {
            emits = emits.and(StopWished {
                run: live.id.clone(),
                stop_by: cmd.stop_by,
                by: self.who_stops(&cmd.caller),
            });
        }
        if !self.already_stopped() {
            emits = emits.and(SeatStopped {});
        }
        Ok(match self.live() {
            Some(_) => emits.and(CloseAsked {}),
            None => emits.and(SeatClosed {
                worktree: self.worktree_record(),
            }),
        })
    }
}
