//! What the commands decide. Whatever a decision needs beyond the stream comes in the command: the settings'
//! times, what the role's file says, and who sends, which the daemon sets from the connection.

use angzarr_embedded::markup::Failed;
use worker_rules::{check_name, run_id, wakes_stopped, Accepted, MessageId, Sender};

use crate::convert::{ids, patience_of, rule_way, times_of};
use crate::default_worker::{DefaultWorker, Live};
use crate::domain::*;
use words::domain::Text;

/// The setting that lets a role with its prompts off run on the host; a refusal names it.
pub const PROMPTS_OFF_SETTING: &str = "allow_prompts_off_on_host";

const CONTAINER: &str = "container";

fn refuse<R: From<E>, E>(refusal: E) -> Failed<R> {
    Failed::from(R::from(refusal))
}

/// Whether a child's worktree record says something true of it, and a worker of a person's says where it works.
fn worktree_fits(kind: Kind, worktree: &Worktree) -> bool {
    match (kind, &worktree.record) {
        (Kind::Child, WorktreeRecord::Made(_)) => true,
        (Kind::Child, WorktreeRecord::Without(w)) => w.why != Why::Terminal,
        (Kind::Terminal | Kind::OneOff, WorktreeRecord::Without(w)) => w.why == Why::Terminal,
        (Kind::Terminal | Kind::OneOff, WorktreeRecord::Made(_)) => false,
    }
}

impl DefaultWorker {
    pub(crate) fn live(&self) -> Option<&Live> {
        self.run.as_ref().filter(|run| !run.ended)
    }

    pub(crate) fn shut(&self) -> bool {
        self.closed || self.closing
    }

    /// Whether `caller` has no worker of this name to deal with: none was opened, or it is a one-off request, which is no worker to a
    /// person or an agent (to the daemon it is, so that all agents can be stopped). The one place that says it; `None` for a
    /// command that has no caller (a resume: a person's).
    fn unknown_to(&self, caller: Option<&Caller>) -> bool {
        !self.opened
            || (self.kind == Some(Kind::OneOff)
                && caller.is_none_or(|c| c.origin != Origin::Daemon))
    }

    /// Who is writing, as this worker sees them: its person, its own orchestrator, or anybody else.
    fn sender(&self, caller: &Caller) -> Sender {
        match caller.origin {
            Origin::Person | Origin::Daemon => Sender::Person,
            Origin::Agent if !caller.worker.is_empty() && caller.worker == self.orchestrator => {
                Sender::Orchestrator
            }
            Origin::Agent => Sender::Other,
        }
    }

    /// Whether this caller may stop and close the worker: a person, or the orchestrator of a child, never another.
    fn may_end(&self, caller: &Caller) -> Result<(), NotYourChild> {
        match self.sender(caller) {
            Sender::Person | Sender::Orchestrator => Ok(()),
            Sender::Other => Err(NotYourChild {
                worker: self.name.clone(),
                orchestrator: self.orchestrator.clone(),
                caller: caller.worker.clone(),
            }),
        }
    }

    /// Who asked for a stop, as the record says it: empty for the person, the worker's name for its orchestrator.
    fn who_stops(&self, caller: &Caller) -> String {
        match caller.origin {
            Origin::Person | Origin::Daemon => String::new(),
            Origin::Agent => caller.worker.clone(),
        }
    }

    /// The id of the next run, which the worker names itself: its name and the number of the run, whoever wishes it.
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
            cut: ids(&self.cut),
        }
    }

    /// The times of a command, when they are given and are not the ones that stand. [inferred] The worker has no setting to
    /// read, and a fact from a runner cannot carry one, so each command of the daemon brings the times as they are set,
    /// and the worker keeps the last; a zero time of giving up is "not given".
    fn times_changed(&self, times: &Times) -> Option<TimesSet> {
        patience_of(times)
            .filter(|new| *new != self.patience)
            .map(|new| TimesSet {
                times: times_of(&new),
            })
    }

    pub(crate) fn decide_open(
        &self,
        cmd: &OpenWorker,
        ctx: &Context,
    ) -> Result<OpenWorkerEmits<Self>, Failed<OpenWorkerRefuses>> {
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
        let opened = WorkerOpened {
            name: cmd.name.clone(),
            kind: cmd.kind,
            orchestrator: cmd.orchestrator.clone(),
            loadout: cmd.loadout.clone(),
            title: cmd.title.clone(),
            worktree: cmd.worktree.clone(),
            prompts_off_on_host: prompts_off,
            times: cmd.times.clone(),
        };
        let mut emits = OpenWorkerEmits::from(opened);
        if !cmd.task.id.is_empty() {
            emits = emits.and(MessageAccepted {
                text: cmd.task.clone(),
                run: String::new(),
            });
            // A one-off request has no worker of its own to title.
            if cmd.kind != Kind::OneOff {
                emits = emits.and(TitleWanted {
                    key: 0,
                    text: cmd.task.text.clone(),
                    attempt: 0,
                    by_person: false,
                });
            }
        }
        let wished = RunWished {
            run: run_id(&cmd.name, 1),
            why: Wish::Opened,
            resume: String::new(),
            again: Vec::new(),
            since: ctx.recorded_at(),
            cut: Vec::new(),
        };
        Ok(emits.and(wished))
    }

    pub(crate) fn decide_resume(
        &self,
        cmd: &ResumeWorker,
        ctx: &Context,
    ) -> Result<ResumeWorkerEmits<Self>, Failed<ResumeWorkerRefuses>> {
        if self.unknown_to(None) {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        if let (Some(live), Some(kind)) = (self.live(), self.kind) {
            return Err(refuse(WorkerInUse {
                worker: self.name.clone(),
                since: live.since,
                kind,
                orchestrator: self.orchestrator.clone(),
            }));
        }
        let wished = self.run_wished(ctx, Wish::Resumed);
        Ok(match self.times_changed(&cmd.times) {
            Some(set) => ResumeWorkerEmits::from(set).and(wished),
            None => wished.into(),
        })
    }

    /// Whether a message that comes for a worker with no run starts one. [inferred] A message that comes while a run is
    /// being stopped, and one that comes while a restart is due, only waits. A child that waits for its next message
    /// does; a restart that is due, or a run that is being stopped, is not hurried; what was stopped or given up
    /// starts for its person and its orchestrator only; a worker of a person has no terminal to start on.
    fn starts_for(&self, sender: Sender) -> bool {
        let Some(kind) = self.kind else { return false };
        if kind != Kind::Child || self.due.is_some() {
            return false;
        }
        match self.stopped || self.given_up {
            true => wakes_stopped(worker_rules::WorkerKind::Child, sender),
            false => true,
        }
    }

    pub(crate) fn decide_send(
        &self,
        cmd: &SendToWorker,
        ctx: &Context,
    ) -> Result<SendToWorkerEmits<Self>, Failed<SendToWorkerRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        let Text { id, way, .. } = &cmd.text;
        let mut mail = self.mail.clone();
        if mail.accept(MessageId::from(id.as_str()), rule_way(*way), false) == Accepted::Known {
            return Ok(SendToWorkerEmits::none());
        }
        let mut emits = SendToWorkerEmits::none();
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
        // The first message of a conversation is what its title is made of, asked for once for the conversation. What ctxloom itself
        // says (a notice) is no part of the work, and titles nothing. [inferred]
        if !self.title_asked.contains(&self.cleared)
            && self.kind != Some(Kind::OneOff)
            && cmd.text.from != "ctxloom"
        {
            emits = emits.and(TitleWanted {
                key: self.cleared,
                text: cmd.text.text.clone(),
                attempt: 0,
                by_person: false,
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
        match (fits, worker_rules::title_made_of(&fact.title)) {
            (true, Some(title)) => TitleSet {
                key: fact.key,
                title,
                by_hand: false,
            }
            .into(),
            _ => RecordTitleEmits::none(),
        }
    }

    /// A clear: the conversation is forgotten at once, and the run that lives ends as cleared when its turn has ended. A stop
    /// that is under way wins over the run's end, but not over the forgetting. [inferred] A worker of a person is cleared by typing.
    pub(crate) fn decide_clear(
        &self,
        cmd: &ClearWorker,
    ) -> Result<ClearWorkerEmits<Self>, Failed<ClearWorkerRefuses>> {
        if !self.opened {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<ClearWorkerRefuses, _>)?;
        if matches!(self.kind, Some(Kind::Terminal | Kind::OneOff)) {
            return Err(refuse(NotClearable {
                worker: self.name.clone(),
            }));
        }
        let run = match self.live() {
            Some(live) if !self.stopped && self.clearing.is_none() => live.id.clone(),
            _ => String::new(),
        };
        if run.is_empty() && self.conversation.is_empty() {
            return Ok(ClearWorkerEmits::none());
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
        cmd: &StopWorker,
    ) -> Result<StopWorkerEmits<Self>, Failed<StopWorkerRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.closed {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<StopWorkerRefuses, _>)?;
        let mut emits = StopWorkerEmits::none();
        if let (Some(live), false) = (self.live(), self.stopped) {
            emits = emits.and(StopWished {
                run: live.id.clone(),
                stop_by: cmd.stop_by,
                by: self.who_stops(&cmd.caller),
            });
        }
        if !self.already_stopped() {
            emits = emits.and(WorkerStopped {});
        }
        Ok(emits)
    }

    pub(crate) fn decide_close(
        &self,
        cmd: &CloseWorker,
    ) -> Result<CloseWorkerEmits<Self>, Failed<CloseWorkerRefuses>> {
        if self.unknown_to(Some(&cmd.caller)) {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.closed {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        self.may_end(&cmd.caller)
            .map_err(refuse::<CloseWorkerRefuses, _>)?;
        if self.shut() {
            return Ok(CloseWorkerEmits::none());
        }
        let mut emits = CloseWorkerEmits::none();
        if let (Some(live), false) = (self.live(), self.stopped) {
            emits = emits.and(StopWished {
                run: live.id.clone(),
                stop_by: cmd.stop_by,
                by: self.who_stops(&cmd.caller),
            });
        }
        if !self.already_stopped() {
            emits = emits.and(WorkerStopped {});
        }
        Ok(match self.live() {
            Some(_) => emits.and(CloseAsked {
                call: cmd.call.clone(),
                family: cmd.family.clone(),
            }),
            None => emits.and(WorkerClosed {
                worktree: self.worktree_record(),
                call: cmd.call.clone(),
                family: cmd.family.clone(),
            }),
        })
    }
}

impl DefaultWorker {
    /// How the close of the worktree ended, once, for a closed worker that made a tree: the first answer stands, because a later start
    /// must not do again what was done (the folder may hold what the person has put there since).
    pub(crate) fn decide_tree_ended(&self, fact: &RecordTreeEnded) -> RecordTreeEndedEmits {
        let made = matches!(
            self.worktree.as_ref().map(|w| &w.record),
            Some(WorktreeRecord::Made(_))
        );
        match self.closed && made && self.tree_ended.is_none() {
            true => TreeEnded {
                end: fact.end,
                folder: fact.folder.clone(),
                ignored: fact.ignored.clone(),
                why: fact.why.clone(),
            }
            .into(),
            false => RecordTreeEndedEmits::none(),
        }
    }
}
