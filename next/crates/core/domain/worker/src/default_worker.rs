//! DefaultWorker: the state of a worker and its generated interface, which only delegates. The decisions are in
//! `commands.rs` and `facts.rs`, the folds in `apply.rs`.

use angzarr_embedded::Timestamp;
use worker_rules::{Mailbox, MessageId, Patience};

use crate::domain::*;

/// The run that the worker wished last: the only one whose reports count.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Live {
    pub id: String,
    pub since: Timestamp,
    pub connected: bool,
    /// Its end was recorded; what it still reports is late.
    pub ended: bool,
}

/// What the worker waits for in order to do the next thing by itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Due {
    /// A new run, at this moment.
    Restart { at: Timestamp },
    /// Giving up, at this moment: a try that would fall at or after it is no try.
    GiveUp { at: Timestamp },
}

/// The crashes in a row, since the last turn that was answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Streak {
    pub first: Option<Timestamp>,
    pub tries: u32,
}

#[derive(Clone, Debug, Default)]
pub struct DefaultWorker {
    pub(crate) opened: bool,
    pub(crate) name: String,
    pub(crate) kind: Option<Kind>,
    pub(crate) orchestrator: String,
    pub(crate) worktree: Option<Worktree>,
    pub(crate) conversation: String,
    /// The run whose agent's conversation was recorded last: its first conversation is never taken for a clear.
    pub(crate) agent_in: Option<String>,
    pub(crate) run: Option<Live>,
    /// Runs wished so far: the alarm makes the id of the next one from it.
    pub(crate) runs: u32,
    pub(crate) mail: Mailbox,
    /// The run that each message was last handed over in.
    pub(crate) handed_by: std::collections::BTreeMap<String, String>,
    /// Answered by a turn that was reported before its hand-over: answered, once that comes.
    pub(crate) early: Vec<MessageId>,
    /// Handed over in the run that lives and not named by any turn that was reported: not known to be in the agent's conversation.
    pub(crate) fresh: Vec<MessageId>,
    /// What the turns of the run that lives have named, whether or not it was handed over by then: in the conversation.
    pub(crate) named: Vec<MessageId>,
    /// What a crash gave back, until a run is wished that is given it.
    pub(crate) again: Vec<MessageId>,
    /// Those of `again` that an end on purpose gave back.
    pub(crate) cut: Vec<MessageId>,
    /// What the order of the run that was wished last carries as given again.
    pub(crate) offered: Vec<MessageId>,
    pub(crate) stopped: bool,
    /// The run whose conversation is being cleared: it ends when its turn has, and what is sent meanwhile waits for the next one.
    pub(crate) clearing: Option<String>,
    /// The conversations of the worker so far, counted from none: the number of the present one, which a title is made for.
    pub(crate) cleared: u32,
    /// The conversations whose title was asked for, and those whose call is over; the one that the person set by hand.
    pub(crate) title_asked: std::collections::BTreeSet<u32>,
    pub(crate) title_over: std::collections::BTreeSet<u32>,
    pub(crate) title_by_hand: Option<u32>,
    /// What each conversation's title is made of: its first message. The latest try of each, the tries whose call was recorded, and the
    /// conversation whose title was retried after a usage limit, which is once.
    pub(crate) title_text: std::collections::BTreeMap<u32, String>,
    pub(crate) title_try: std::collections::BTreeMap<u32, u32>,
    pub(crate) title_called: std::collections::BTreeSet<(u32, u32)>,
    pub(crate) title_retried: std::collections::BTreeSet<u32>,
    /// The retry that waits for its alarm: conversation, try, moment.
    pub(crate) title_retry: Option<(u32, u32, Timestamp)>,
    pub(crate) closing: bool,
    /// How the close of the worktree ended, once it has: the first answer stands.
    pub(crate) tree_ended: Option<TreeEnd>,
    pub(crate) closed: bool,
    /// The stop that is waited for: its run and the moment it is ended by force.
    pub(crate) stop_by: Option<(String, Timestamp)>,
    /// The run that has taken the stop wished of it, and the run that has taken the clear: the daemon's answer waits for each.
    pub(crate) stop_taken: Option<String>,
    pub(crate) clear_taken: Option<String>,
    pub(crate) streak: Streak,
    /// When the last run ended, which is when a crash of it counts from.
    pub(crate) ended_at: Option<Timestamp>,
    pub(crate) due: Option<Due>,
    pub(crate) given_up: bool,
    pub(crate) patience: Patience,
    /// The permission asks, by the call that raised each.
    pub(crate) asks: std::collections::BTreeMap<String, crate::asks::WorkerAsk>,
}

impl Worker for DefaultWorker {
    fn open_worker(
        &self,
        cmd: &OpenWorker,
        ctx: &Context,
    ) -> Result<OpenWorkerEmits<Self>, Failed<OpenWorkerRefuses>> {
        self.decide_open(cmd, ctx)
    }
    fn resume_worker(
        &self,
        cmd: &ResumeWorker,
        ctx: &Context,
    ) -> Result<ResumeWorkerEmits<Self>, Failed<ResumeWorkerRefuses>> {
        self.decide_resume(cmd, ctx)
    }
    fn send_to_worker(
        &self,
        cmd: &SendToWorker,
        ctx: &Context,
    ) -> Result<SendToWorkerEmits<Self>, Failed<SendToWorkerRefuses>> {
        self.decide_send(cmd, ctx)
    }
    fn stop_worker(
        &self,
        cmd: &StopWorker,
        _: &Context,
    ) -> Result<StopWorkerEmits<Self>, Failed<StopWorkerRefuses>> {
        self.decide_stop(cmd)
    }
    fn close_worker(
        &self,
        cmd: &CloseWorker,
        _: &Context,
    ) -> Result<CloseWorkerEmits<Self>, Failed<CloseWorkerRefuses>> {
        self.decide_close(cmd)
    }
    fn clear_worker(
        &self,
        cmd: &ClearWorker,
        _: &Context,
    ) -> Result<ClearWorkerEmits<Self>, Failed<ClearWorkerRefuses>> {
        self.decide_clear(cmd)
    }
    fn record_title(&self, fact: &RecordTitle, _: &Context) -> Result<RecordTitleEmits, Bug> {
        Ok(self.decide_title(fact))
    }
    fn record_title_called(
        &self,
        fact: &RecordTitleCalled,
        _: &Context,
    ) -> Result<RecordTitleCalledEmits, Bug> {
        Ok(self.decide_title_called(fact))
    }
    fn record_tree_ended(
        &self,
        fact: &RecordTreeEnded,
        _: &Context,
    ) -> Result<RecordTreeEndedEmits, Bug> {
        Ok(self.decide_tree_ended(fact))
    }
    fn record_title_failed(
        &self,
        fact: &RecordTitleFailed,
        _: &Context,
    ) -> Result<RecordTitleFailedEmits, Bug> {
        Ok(self.decide_title_failed(fact))
    }
    fn retitle_worker(
        &self,
        cmd: &RetitleWorker,
        _: &Context,
    ) -> Result<RetitleWorkerEmits<Self>, Failed<RetitleWorkerRefuses>> {
        self.decide_retitle(cmd)
    }
    fn record_start_noted(
        &self,
        fact: &RecordStartNoted,
        _: &Context,
    ) -> Result<RecordStartNotedEmits, Bug> {
        Ok(self.decide_start_noted(fact))
    }
    fn record_runner_connected(
        &self,
        fact: &RecordRunnerConnected,
        _: &Context,
    ) -> Result<RecordRunnerConnectedEmits, Bug> {
        Ok(self.decide_connected(fact))
    }
    fn record_agent_started(
        &self,
        fact: &RecordAgentStarted,
        _: &Context,
    ) -> Result<RecordAgentStartedEmits, Bug> {
        Ok(self.decide_agent_started(fact))
    }
    fn record_handed_over(
        &self,
        fact: &RecordHandedOver,
        _: &Context,
    ) -> Result<RecordHandedOverEmits, Bug> {
        Ok(self.decide_handed_over(fact))
    }
    fn record_turn_done(
        &self,
        fact: &RecordTurnDone,
        _: &Context,
    ) -> Result<RecordTurnDoneEmits, Bug> {
        Ok(self.decide_turn_done(fact))
    }
    fn record_limit_waiting(
        &self,
        fact: &RecordLimitWaiting,
        _: &Context,
    ) -> Result<RecordLimitWaitingEmits, Bug> {
        Ok(self.decide_limit_waiting(fact))
    }
    fn record_run_ended(
        &self,
        fact: &RecordRunEnded,
        _: &Context,
    ) -> Result<RecordRunEndedEmits, Bug> {
        Ok(self
            .decide_run_ended(fact)
            .into_iter()
            .map(RecordRunEndedEmits::from)
            .collect())
    }
    fn record_runner_gone(
        &self,
        fact: &RecordRunnerGone,
        _: &Context,
    ) -> Result<RecordRunnerGoneEmits, Bug> {
        Ok(self
            .decide_runner_gone(fact)
            .into_iter()
            .map(RecordRunEndedEmits::from)
            .collect())
    }
    fn record_alarm(
        &self,
        fact: &RecordAlarm,
        ctx: &Context,
    ) -> Result<WorkerRecordAlarmEmits, Bug> {
        Ok(self.decide_alarm(fact, ctx))
    }
    fn record_asked(&self, fact: &RecordAsked, _: &Context) -> Result<RecordAskedEmits, Bug> {
        Ok(self.decide_asked(fact))
    }
    fn record_stop_taken(
        &self,
        fact: &RecordStopTaken,
        _: &Context,
    ) -> Result<RecordStopTakenEmits, Bug> {
        Ok(self.decide_stop_taken(fact))
    }
    fn record_clear_taken(
        &self,
        fact: &RecordClearTaken,
        _: &Context,
    ) -> Result<RecordClearTakenEmits, Bug> {
        Ok(self.decide_clear_taken(fact))
    }
    fn record_ask_ended(
        &self,
        fact: &RecordAskEnded,
        _: &Context,
    ) -> Result<RecordAskEndedEmits, Bug> {
        Ok(self.decide_ask_ended(fact))
    }
    fn answer_ask(
        &self,
        cmd: &AnswerAsk,
        _: &Context,
    ) -> Result<AnswerAskEmits<Self>, Failed<AnswerAskRefuses>> {
        self.decide_answer(cmd)
    }

    fn apply_worker_opened(state: &mut Self, event: &WorkerOpened, _: &PageContext<'_>) {
        state.fold_opened(event);
    }
    fn apply_message_accepted(state: &mut Self, event: &MessageAccepted, _: &PageContext<'_>) {
        state.fold_accepted(event);
    }
    fn apply_run_wished(state: &mut Self, event: &RunWished, _: &PageContext<'_>) {
        state.fold_wished(event);
    }
    fn apply_times_set(state: &mut Self, event: &TimesSet, _: &PageContext<'_>) {
        state.fold_times(event);
    }
    fn apply_stop_wished(state: &mut Self, event: &StopWished, _: &PageContext<'_>) {
        state.fold_stop_wished(event);
    }
    fn apply_clear_wished(state: &mut Self, event: &ClearWished, _: &PageContext<'_>) {
        state.fold_clear_wished(event);
    }
    fn apply_title_wanted(state: &mut Self, event: &TitleWanted, _: &PageContext<'_>) {
        state.fold_title_wanted(event);
    }
    fn apply_title_called(state: &mut Self, event: &TitleCalled, _: &PageContext<'_>) {
        state.title_called.insert((event.key, event.attempt));
    }
    fn apply_title_retry_due(state: &mut Self, event: &TitleRetryDue, _: &PageContext<'_>) {
        state.fold_title_retry_due(event);
    }
    fn apply_title_set(state: &mut Self, event: &TitleSet, _: &PageContext<'_>) {
        state.fold_title_set(event);
    }
    fn apply_title_failed(state: &mut Self, event: &TitleFailed, _: &PageContext<'_>) {
        state.title_over.insert(event.key);
    }
    fn apply_tree_ended(state: &mut Self, event: &TreeEnded, _: &PageContext<'_>) {
        state.fold_tree_ended(event);
    }
    fn apply_stop_overdue(state: &mut Self, _: &StopOverdue, _: &PageContext<'_>) {
        state.stop_by = None;
    }
    fn apply_worker_stopped(state: &mut Self, _: &WorkerStopped, _: &PageContext<'_>) {
        state.fold_stopped();
    }
    fn apply_close_asked(state: &mut Self, _: &CloseAsked, _: &PageContext<'_>) {
        state.closing = true;
    }
    fn apply_worker_closed(state: &mut Self, _: &WorkerClosed, _: &PageContext<'_>) {
        state.fold_closed();
    }
    fn apply_start_noted(_: &mut Self, _: &StartNoted, _: &PageContext<'_>) {}
    fn apply_stop_taken(state: &mut Self, event: &StopTaken, _: &PageContext<'_>) {
        state.stop_taken = Some(event.run.clone());
    }
    fn apply_clear_taken(state: &mut Self, event: &ClearTaken, _: &PageContext<'_>) {
        state.clear_taken = Some(event.run.clone());
    }
    fn apply_runner_connected(state: &mut Self, event: &RunnerConnected, _: &PageContext<'_>) {
        state.fold_connected(event);
    }
    fn apply_agent_started(state: &mut Self, event: &AgentStarted, _: &PageContext<'_>) {
        state.fold_agent_started(event);
    }
    fn apply_handed_over(state: &mut Self, event: &HandedOver, _: &PageContext<'_>) {
        state.fold_handed(event);
    }
    fn apply_message_maybe_lost(state: &mut Self, event: &MessageMaybeLost, _: &PageContext<'_>) {
        state.fold_maybe_lost(event);
    }
    fn apply_turn_done(state: &mut Self, event: &TurnDone, _: &PageContext<'_>) {
        state.fold_turn_done(event);
    }
    fn apply_limit_waiting(_: &mut Self, _: &LimitWaiting, _: &PageContext<'_>) {
        // What the worker is at is the list's to show: the worker decides nothing from it.
    }
    fn apply_run_ended(state: &mut Self, event: &RunEnded, _: &PageContext<'_>) {
        state.fold_ended(event);
    }
    fn apply_restart_due(state: &mut Self, event: &RestartDue, _: &PageContext<'_>) {
        state.fold_restart_due(event);
    }
    fn apply_give_up_due(state: &mut Self, event: &GiveUpDue, _: &PageContext<'_>) {
        state.fold_give_up_due(event);
    }
    fn apply_ask_raised(state: &mut Self, event: &AskRaised, _: &PageContext<'_>) {
        state.fold_ask_raised(event);
    }
    fn apply_ask_answered(state: &mut Self, event: &AskAnswered, _: &PageContext<'_>) {
        state.fold_ask_answered(event);
    }
    fn apply_ask_ended(state: &mut Self, event: &AskEnded, _: &PageContext<'_>) {
        state.fold_ask_ended(event);
    }
    fn apply_worker_given_up(state: &mut Self, event: &WorkerGivenUp, _: &PageContext<'_>) {
        state.fold_given_up(event);
    }
}
