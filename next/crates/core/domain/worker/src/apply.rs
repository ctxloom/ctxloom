//! What the events do to the state: assignments, and one call into the mailbox each.

use worker_rules::MessageId;

use crate::convert::{message_ids, patience_of, rule_way};
use crate::default_worker::{DefaultWorker, Due, Live, Streak};
use crate::domain::*;
use words::domain::TurnEnd;

impl DefaultWorker {
    pub(crate) fn fold_stop_wished(&mut self, event: &StopWished) {
        self.stop_by = Some((event.run.clone(), event.stop_by));
    }

    /// The conversation is over: a run that is lost now resumes nothing, and the run named ends as cleared.
    pub(crate) fn fold_clear_wished(&mut self, event: &ClearWished) {
        self.conversation.clear();
        self.cleared += 1;
        // A message whose turn a stop cut on purpose is not given to the conversation that comes: the person stopped it, and a clear
        // forgets what the conversation held, the turn with it. What waited besides is given.
        for id in std::mem::take(&mut self.cut) {
            self.again.retain(|again| *again != id);
            self.mail.given(&id);
            self.mail.answered(&[id]);
        }
        if !event.run.is_empty() {
            self.clearing = Some(event.run.clone());
        }
    }

    /// The agent is in a conversation: another than the one that stood, when there was one, is the next conversation (a clear that
    /// the person typed).
    pub(crate) fn fold_agent_started(&mut self, event: &AgentStarted) {
        // The first conversation of a run is the one it begins with: the one that was resumed, or a new one when the file of that was never
        // written. Only a conversation that changes within a run is a clear that the person typed.
        let first_of_run = self.agent_in.as_deref() != Some(event.run.as_str());
        if !first_of_run && !self.conversation.is_empty() && self.conversation != event.conversation
        {
            self.cleared += 1;
        }
        self.agent_in = Some(event.run.clone());
        self.conversation.clone_from(&event.conversation);
    }

    pub(crate) fn fold_title_set(&mut self, event: &TitleSet) {
        self.title_over.insert(event.key);
        if event.by_hand {
            self.title_by_hand = Some(event.key);
        }
    }

    pub(crate) fn fold_stopped(&mut self) {
        self.stopped = true;
        self.due = None;
    }

    pub(crate) fn fold_tree_ended(&mut self, event: &TreeEnded) {
        self.tree_ended = Some(event.end);
    }

    pub(crate) fn fold_closed(&mut self) {
        self.closed = true;
        self.due = None;
    }

    /// The runner of the present run reported itself: from then on the run has lived since that moment, by the clock of the
    /// runner that said it (a fact that names none leaves the moment of the wish).
    pub(crate) fn fold_connected(&mut self, event: &RunnerConnected) {
        if let Some(run) = self.run.as_mut().filter(|run| run.id == event.run) {
            run.connected = true;
            if event.at != angzarr_embedded::Timestamp::UNIX_EPOCH {
                run.since = event.at;
            }
        }
    }

    pub(crate) fn fold_restart_due(&mut self, event: &RestartDue) {
        self.due = Some(Due::Restart { at: event.at });
        self.count_crashes(event.tries);
    }

    pub(crate) fn fold_give_up_due(&mut self, event: &GiveUpDue) {
        self.due = Some(Due::GiveUp { at: event.at });
        self.count_crashes(event.tries);
    }

    pub(crate) fn fold_given_up(&mut self, event: &WorkerGivenUp) {
        self.given_up = true;
        self.due = None;
        self.count_crashes(event.tries);
    }

    /// One recorded event, folded as the generated `apply_*` fold it. For whoever reads a worker's whole stream and needs what the
    /// worker itself works out (its mail), so that the two cannot drift apart.
    pub fn fold_event(&mut self, event: &WorkerEvent) {
        match event {
            WorkerEvent::WorkerOpened(e) => self.fold_opened(e),
            WorkerEvent::MessageAccepted(e) => self.fold_accepted(e),
            WorkerEvent::RunWished(e) => self.fold_wished(e),
            WorkerEvent::TimesSet(e) => self.fold_times(e),
            WorkerEvent::StopWished(e) => self.fold_stop_wished(e),
            WorkerEvent::ClearWished(e) => self.fold_clear_wished(e),
            WorkerEvent::StopOverdue(_) => self.stop_by = None,
            WorkerEvent::WorkerStopped(_) => self.fold_stopped(),
            WorkerEvent::CloseAsked(_) => self.closing = true,
            WorkerEvent::WorkerClosed(_) => self.fold_closed(),
            WorkerEvent::TreeEnded(e) => self.fold_tree_ended(e),
            WorkerEvent::RunnerConnected(e) => self.fold_connected(e),
            WorkerEvent::AgentStarted(e) => self.fold_agent_started(e),
            WorkerEvent::TitleWanted(e) => self.fold_title_wanted(e),
            WorkerEvent::TitleCalled(e) => {
                self.title_called.insert((e.key, e.attempt));
            }
            WorkerEvent::TitleRetryDue(e) => self.fold_title_retry_due(e),
            WorkerEvent::TitleSet(e) => self.fold_title_set(e),
            WorkerEvent::TitleFailed(e) => {
                self.title_over.insert(e.key);
            }
            WorkerEvent::HandedOver(e) => self.fold_handed(e),
            WorkerEvent::MessageMaybeLost(e) => self.fold_maybe_lost(e),
            WorkerEvent::TurnDone(e) => self.fold_turn_done(e),
            WorkerEvent::RunEnded(e) => self.fold_ended(e),
            WorkerEvent::RestartDue(e) => self.fold_restart_due(e),
            // The list shows it; the worker decides nothing from it.
            WorkerEvent::LimitWaiting(_) | WorkerEvent::StartNoted(_) => {}
            WorkerEvent::StopTaken(e) => self.stop_taken = Some(e.run.clone()),
            WorkerEvent::ClearTaken(e) => self.clear_taken = Some(e.run.clone()),
            WorkerEvent::GiveUpDue(e) => self.fold_give_up_due(e),
            WorkerEvent::WorkerGivenUp(e) => self.fold_given_up(e),
            WorkerEvent::AskRaised(e) => self.fold_ask_raised(e),
            WorkerEvent::AskAnswered(e) => self.fold_ask_answered(e),
            WorkerEvent::AskEnded(e) => self.fold_ask_ended(e),
        }
    }

    /// The ids that wait for a run, in the mailbox's own order, after these events.
    pub fn waiting_after(events: &[WorkerEvent]) -> Vec<String> {
        let mut worker = DefaultWorker::default();
        for event in events {
            worker.fold_event(event);
        }
        worker
            .mail
            .waiting()
            .iter()
            .map(ToString::to_string)
            .collect()
    }
    pub(crate) fn fold_opened(&mut self, event: &WorkerOpened) {
        self.opened = true;
        self.name.clone_from(&event.name);
        self.kind = Some(event.kind);
        self.orchestrator.clone_from(&event.orchestrator);
        self.worktree = Some(event.worktree.clone());
        self.patience = patience_of(&event.times).unwrap_or_default();
    }

    pub(crate) fn fold_accepted(&mut self, event: &MessageAccepted) {
        let text = &event.text;
        self.mail
            .accept(MessageId::from(text.id.as_str()), rule_way(text.way));
    }

    pub(crate) fn fold_times(&mut self, event: &TimesSet) {
        self.patience = patience_of(&event.times).unwrap_or_default();
    }

    /// [inferred] The crashes in a row begin again at every wish but the alarm's, and at every answered turn.
    /// A run is wished: the one that lives now, with nothing due and nothing stopped. Every wish but the
    /// alarm's restart begins the crashes again, since somebody came back.
    pub(crate) fn fold_wished(&mut self, event: &RunWished) {
        self.run = Some(Live {
            id: event.run.clone(),
            since: event.since,
            connected: false,
            ended: false,
        });
        self.runs += 1;
        self.stopped = false;
        self.given_up = false;
        self.due = None;
        self.stop_by = None;
        self.clearing = None;
        self.early.clear();
        self.fresh.clear();
        self.named.clear();
        self.offered = message_ids(&event.again);
        // The marks "this is a retry" and "its turn was cut on purpose" end when the message is handed over or answered in a run, not
        // when a run is wished: a run that ends before it begins hands over nothing, and the next one must be told the same.
        if event.why == Wish::Cleared {
            // A new conversation holds nothing of the old.
            self.cut.clear();
        }
        if event.why != Wish::Restart {
            self.streak = Streak::default();
        }
    }

    pub(crate) fn fold_turn_done(&mut self, event: &TurnDone) {
        if self.live().is_none_or(|live| live.id != event.run) {
            return self.fold_late_turn(event);
        }
        let named = message_ids(&event.messages);
        self.fresh.retain(|id| !named.contains(id));
        self.named.extend(named.iter().cloned());
        match event.how {
            TurnEnd::Answered | TurnEnd::Failed => self.answered(message_ids(&event.messages)),
            TurnEnd::Cut => self.mail.turn_cut_of(&message_ids(&event.messages)),
            // Not answered, and not failed: what it was given stays given, and is given again if the run is lost.
            TurnEnd::Limit => {}
        }
        if event.how == TurnEnd::Answered {
            self.streak = Streak::default();
        }
    }

    /// A turn of an earlier run, or of this one after its end, is reported late. What it answered and is still to be
    /// given again, with no run wished for it, is answered and is not given again; what was given again already stays.
    fn fold_late_turn(&mut self, event: &TurnDone) {
        if !matches!(event.how, TurnEnd::Answered | TurnEnd::Failed) {
            return;
        }
        for id in message_ids(&event.messages) {
            // Not while a wished run holds it in its order: that run may have it already, and it stays given again.
            let unoffered = !self.offered.contains(&id);
            if let Some(at) = self
                .again
                .iter()
                .position(|again| *again == id)
                .filter(|_| unoffered)
            {
                self.again.remove(at);
                self.cut.retain(|cut| *cut != id);
                self.mail.given(&id);
                self.mail.answered(&[id]);
            } else if self.mail.waiting().contains(&id)
                && self.live().is_some_and(|live| !live.connected)
            {
                // Given back to a run that has been wished since (the turn was reported after the wish), whose runner has not yet
                // reported itself. The order may be asked for already (the runner asks before it reports itself), but the old run is
                // settled before the order is made from what waits, so what the order holds is not yet fixed: an answer of an earlier
                // run is an answer, and what waits for the new agent is only what is new. Once the runner is connected the order may
                // be made, and it stays given again.
                self.mail.given(&id);
                self.mail.answered(&[id]);
            }
        }
    }

    /// The agent has it. If its turn was reported first, it is answered too.
    pub(crate) fn fold_handed(&mut self, event: &HandedOver) {
        let id = MessageId::from(event.message.as_str());
        self.handed_by
            .insert(event.message.clone(), event.run.clone());
        let handed = self.mail.given(&id);
        self.unmark(&id);
        if let Some(at) = self.early.iter().position(|early| *early == id) {
            self.early.remove(at);
            self.mail.answered(&[id]);
        } else if handed && !self.named.contains(&id) {
            // Not named by any turn that was reported: not known to be in the agent's conversation, whether or not a turn was
            // reported before it (the first message of a run has none before it).
            self.fresh.push(id);
        }
    }

    /// A message that a run took or answered is no retry and no cut turn any more.
    fn unmark(&mut self, id: &MessageId) {
        self.again.retain(|again| again != id);
        self.cut.retain(|cut| cut != id);
    }

    /// A hand-over told after its run ended: what was waiting is given and done (the person decides what becomes of it), what the next
    /// run was given already stays as that run has it.
    pub(crate) fn fold_maybe_lost(&mut self, event: &MessageMaybeLost) {
        // Told once: a repeat of the same late hand-over finds it known.
        self.handed_by
            .insert(event.message.clone(), event.run.clone());
        if event.given_twice {
            return;
        }
        let id = MessageId::from(event.message.as_str());
        self.unmark(&id);
        self.mail.given(&id);
        self.mail.answered(&[id]);
    }

    /// A turn answered these: what the agent has is answered now, what it has not been handed yet is answered when
    /// that is known.
    fn answered(&mut self, answered: Vec<MessageId>) {
        for id in &answered {
            self.unmark(id);
        }
        let given = self.mail.unanswered();
        let (now, later): (Vec<_>, Vec<_>) =
            answered.into_iter().partition(|id| given.contains(id));
        self.mail.answered(&now);
        let waiting = self.mail.waiting();
        for id in later {
            if waiting.contains(&id) && !self.early.contains(&id) {
                self.early.push(id);
            }
        }
    }

    /// A run ended. What it was given and did not answer is given back to a child or a person's worker that crashed; a cut on purpose
    /// is in the conversation and is not given again.
    pub(crate) fn fold_ended(&mut self, event: &RunEnded) {
        if let Some(run) = self.run.as_mut().filter(|run| run.id == event.run) {
            run.ended = true;
        }
        self.stop_by = None;
        if self.clearing.as_deref() == Some(event.run.as_str()) {
            self.clearing = None;
        }
        // What a turn of this run answered and whose hand-over never came is answered all the same.
        for id in std::mem::take(&mut self.early) {
            self.unmark(&id);
            self.mail.given(&id);
            self.mail.answered(&[id]);
        }
        self.ended_at = Some(event.at);
        let child = self.kind == Some(Kind::Child);
        match event.cause {
            // A person's worker gives back as a child does: nothing starts for her, and the run she starts is asked of its conversation.
            Cause::Crash | Cause::Limit | Cause::Upgrade
                if child || self.kind == Some(Kind::Terminal) =>
            {
                let back = self.mail.crashed();
                self.mark_again(back);
            }
            // A cut on purpose is in the conversation, and is not given again; what was handed over after the last turn, to an agent that
            // was going, and was never in a turn, is not.
            // A clear ends the conversation on purpose: what was handed over after its last turn and never taken is not in it, and waits
            // for the new one.
            Cause::OnPurpose | Cause::Cleared if child => {
                let fresh = std::mem::take(&mut self.fresh);
                let back = self.mail.give_back(&fresh);
                // A stop cut them on purpose; a clear is the new conversation's to begin, and it is given what waited.
                if event.cause == Cause::OnPurpose {
                    for id in &back {
                        if !self.cut.contains(id) {
                            self.cut.push(id.clone());
                        }
                    }
                }
                self.mark_again(back);
                self.mail.turn_cut();
            }
            _ => self.mail.turn_cut(),
        }
    }

    /// What is given again, each once: the marks stay while the message is not handed over, and a second end must not double them.
    fn mark_again(&mut self, back: Vec<MessageId>) {
        for id in back {
            if !self.again.contains(&id) {
                self.again.push(id);
            }
        }
    }

    /// The crashes in a row are counted from the first one: the end of the run that the first try followed.
    pub(crate) fn count_crashes(&mut self, tries: u32) {
        if tries > 0 && self.streak.first.is_none() {
            self.streak.first = self.ended_at;
        }
        self.streak.tries = tries;
    }
}
