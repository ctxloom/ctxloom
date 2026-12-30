//! DefaultRun: the state of one run and what it decides, as `runs-design.md` says it. Every decision is a pure function of the state
//! and the input and returns the events it records; the fold is the one place where the state changes, so that a test and the store
//! fold alike. No clock, no thread, no I/O.

use std::collections::{BTreeMap, BTreeSet};

use words_v2::domain::{Ending, Item, TurnHow, Urgency};

use crate::domain::*;

/// One ask: what the program may be answered, and how it ended.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    ended: Option<AskEnded>,
}

/// What waits, with the place in which it came.
#[derive(Clone, Debug, PartialEq)]
struct Waiting {
    item: Item,
    seq: u64,
}

/// An end that is waited for.
#[derive(Clone, Debug, PartialEq)]
struct EndWait {
    why: Ending,
    begun: bool,
}

/// One run: what waits, what is on its way, the turn, the asks, and whether it is over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefaultRun {
    /// The run's own name, from its launch.
    name: String,
    begun: bool,
    prepared: bool,
    agent_ready: bool,
    over: bool,
    stopping: bool,
    ending: Option<EndWait>,
    ways: Vec<Urgency>,
    seq: u64,
    waiting: Vec<Waiting>,
    /// The guidance of the start, whole, and whether the conversation holds it.
    guidance: Vec<(Item, bool)>,
    on_way: Option<Waiting>,
    /// Handed over and not answered.
    handed: Vec<String>,
    /// Every id taken in, so that a repeat changes nothing.
    seen: BTreeSet<String>,
    /// Refused ones, offered again at the next prompt.
    refused: BTreeSet<String>,
    /// After a typed clear the messages wait until the conversation's guidance has been looked at.
    awaiting_shortened: bool,
    turn: u32,
    turn_running: bool,
    turn_completed: bool,
    turn_cut: bool,
    asks: BTreeMap<String, Ask>,
    hook: String,
    title: String,
    model: String,
    effort: String,
    sent: BTreeSet<String>,
    limit_until: Option<angzarr_embedded::Timestamp>,
    fresh_conversation: bool,
    typed_seen: bool,
}

fn rank(urgency: Urgency) -> u8 {
    match urgency {
        Urgency::Wake => 1,
        Urgency::Steer => 2,
        Urgency::Urgent => 3,
        Urgency::Interrupt => 4,
    }
}

/// The decision and the state it is working on, so that a step sees what the steps before it recorded.
struct Tx {
    state: DefaultRun,
    events: Vec<RunEvent>,
}

impl Tx {
    fn new(state: &DefaultRun) -> Self {
        Self {
            state: state.clone(),
            events: Vec::new(),
        }
    }

    fn push(&mut self, event: impl Into<RunEvent>) {
        let event = event.into();
        self.state.fold(&event);
        self.events.push(event);
    }

    /// Hands over what goes next, if anything can go.
    fn hand_over(&mut self, call: &str) {
        if let Some(item) = self.state.pick() {
            let way = self.state.lowered(item.urgency);
            self.push(MessageHandedOver {
                item,
                way,
                call: call.to_owned(),
            });
        }
    }

    fn close_asks(&mut self) {
        let open: Vec<String> = self
            .state
            .asks
            .iter()
            .filter(|(_, a)| a.ended.is_none())
            .map(|(c, _)| c.clone())
            .collect();
        for call in open {
            self.push(AskEnded {
                call,
                how: AskHow::Closed,
                option: String::new(),
                who: Who::Process,
            });
        }
    }

    fn begin_end_if_due(&mut self) {
        let due = self.state.ending.as_ref().is_some_and(|e| !e.begun) && !self.state.turn_running;
        if due {
            let why = self
                .state
                .ending
                .as_ref()
                .map(|e| e.why)
                .unwrap_or(Ending::Exited);
            self.push(EndBegun { why });
        }
    }

    fn done(self) -> Vec<RunEvent> {
        self.events
    }
}

impl DefaultRun {
    /// The run's state after `events`, in order.
    pub fn folded(events: impl IntoIterator<Item = RunEvent>) -> Self {
        let mut run = Self::default();
        for event in events {
            run.fold(&event);
        }
        run
    }

    /// Folds one event.
    pub fn fold(&mut self, event: &RunEvent) {
        match event {
            RunEvent::RunBegun(e) => self.fold_begun(e),
            RunEvent::RunPrepared(e) => self.fold_prepared(e),
            RunEvent::AgentStarted(_) => self.agent_ready = true,
            RunEvent::MessagePosted(e) => self.fold_posted(e),
            RunEvent::MessageHandedOver(e) => self.fold_handed_over(e),
            RunEvent::MessageGiven(_) => self.fold_given(),
            RunEvent::MessageNotTaken(e) => self.fold_not_taken(&e.id),
            RunEvent::TurnStarted(e) => self.fold_turn_started(e),
            RunEvent::TurnEnded(e) => self.fold_turn_ended(e),
            RunEvent::ConversationShortened(e) => self.fold_shortened(e),
            RunEvent::TitleMade(e) => self.title = e.title.clone(),
            RunEvent::ModelChosen(e) => {
                self.model = e.model.clone();
                if !e.effort.is_empty() {
                    self.effort = e.effort.clone();
                }
            }
            RunEvent::MessageSent(e) => {
                self.sent.insert(e.id.clone());
            }
            RunEvent::LimitReached(e) => self.limit_until = Some(e.until),
            RunEvent::StopAsked(_) => self.stopping = true,
            RunEvent::EndAsked(e) => {
                if e.why == Ending::Limit {
                    self.limit_until = Some(e.until);
                }
                self.ending = Some(EndWait {
                    why: e.why,
                    begun: false,
                });
            }
            RunEvent::EndBegun(_) => {
                if let Some(e) = &mut self.ending {
                    e.begun = true;
                }
            }
            RunEvent::AskRaised(e) => {
                self.asks.insert(e.call.clone(), Ask { ended: None });
            }
            RunEvent::AskEnded(e) => {
                if let Some(a) = self.asks.get_mut(&e.call) {
                    a.ended = Some(e.clone());
                }
            }
            RunEvent::RunEnded(_) => self.over = true,
        }
    }

    /// Posted: it waits; guidance, or no item at all, ends the wait of the messages for the present guidance.
    fn fold_posted(&mut self, e: &MessagePosted) {
        if e.complete {
            self.awaiting_shortened = false;
            return;
        }
        if e.item.guidance {
            self.awaiting_shortened = false;
        }
        self.accept(&e.item);
    }

    fn fold_prepared(&mut self, e: &RunPrepared) {
        self.prepared = true;
        for id in e.answered.iter().chain(e.cut.iter()) {
            self.waiting.retain(|w| &w.item.id != id);
        }
        self.handed.extend(e.cut.iter().cloned());
    }

    fn fold_handed_over(&mut self, e: &MessageHandedOver) {
        self.seen.insert(e.item.id.clone());
        let at = self.waiting.iter().position(|w| w.item.id == e.item.id);
        let waiting = match at {
            Some(at) => self.waiting.remove(at),
            None => self.next_waiting(e.item.clone()),
        };
        self.on_way = Some(waiting);
        if !e.call.is_empty() {
            self.hook = e.call.clone();
        }
    }

    /// The one on its way is had by the agent: guidance is held by the conversation, a message is handed over and not answered.
    fn fold_given(&mut self) {
        let Some(w) = self.on_way.take() else { return };
        if !w.item.guidance {
            self.handed.push(w.item.id);
            return;
        }
        self.hold_guidance(w.item);
    }

    /// The conversation holds this guidance now; a correction that came during the run is among what a compaction can lose.
    fn hold_guidance(&mut self, item: Item) {
        match self.guidance.iter_mut().find(|(g, _)| g.id == item.id) {
            Some((_, held)) => *held = true,
            None => self.guidance.push((item, true)),
        }
    }

    fn fold_not_taken(&mut self, id: &str) {
        if self.on_way.as_ref().is_some_and(|w| w.item.id == id) {
            let back = self.on_way.take();
            self.waiting.extend(back);
        }
        self.refused.insert(id.to_owned());
    }

    fn fold_turn_started(&mut self, e: &TurnStarted) {
        self.agent_ready = true;
        self.turn = e.turn;
        self.turn_running = true;
        self.refused.clear();
        if !e.typed.is_empty() {
            self.typed_seen = true;
        }
        let on_way = self
            .on_way
            .as_ref()
            .is_some_and(|w| e.took.contains(&w.item.id));
        if on_way {
            if let Some(w) = self.on_way.take() {
                self.took(w.item);
            }
        }
        // What waited, among them what the agent refused or could not be told, and was taken all the same.
        let taken: Vec<Waiting> = self
            .waiting
            .iter()
            .filter(|w| e.took.contains(&w.item.id))
            .cloned()
            .collect();
        self.waiting.retain(|w| !e.took.contains(&w.item.id));
        for w in taken {
            self.took(w.item);
        }
    }

    /// The agent has it: a message is handed over and not answered, guidance is held by the conversation.
    fn took(&mut self, item: Item) {
        if item.guidance {
            self.hold_guidance(item);
        } else if !self.handed.contains(&item.id) {
            self.handed.push(item.id);
        }
    }

    fn fold_turn_ended(&mut self, e: &TurnEnded) {
        self.handed.retain(|id| !e.settles.contains(id));
        if !e.goes_on {
            self.turn_running = false;
        }
        match e.how {
            TurnHow::Completed => {
                self.turn_completed = true;
                self.turn_cut = false;
            }
            TurnHow::Interrupted => self.turn_cut = false,
            TurnHow::Cut | TurnHow::Limit => self.turn_cut = true,
        }
    }

    fn fold_shortened(&mut self, e: &ConversationShortened) {
        let lost: Vec<Item> = self
            .guidance
            .iter_mut()
            .filter(|(g, held)| *held && e.lost.contains(&g.id))
            .map(|(g, held)| {
                *held = false;
                g.clone()
            })
            .collect();
        for item in lost {
            self.waiting.retain(|w| w.item.id != item.id);
            self.accept(&item);
        }
    }

    fn fold_begun(&mut self, e: &RunBegun) {
        self.begun = true;
        self.name = e.launch.run.clone();
        self.ways = e.launch.ways.clone();
        self.model = e.launch.model.clone();
        self.effort = e.launch.effort.clone();
        self.fresh_conversation = e.launch.conversation.is_empty() && !e.launch.titled;
        for m in &e.launch.owed {
            let item = Item {
                id: m.id.clone(),
                text: m.text.clone(),
                urgency: m.urgency,
                guidance: false,
                from: m.from.clone(),
                accepted: m.accepted,
            };
            self.accept(&item);
        }
        for piece in &e.launch.guidance {
            self.seen.insert(piece.id.clone());
            self.guidance.push((
                Item {
                    id: piece.id.clone(),
                    text: piece.text.clone(),
                    urgency: Urgency::Wake,
                    guidance: true,
                    from: String::new(),
                    accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                },
                true,
            ));
        }
        if e.took_over != TookOver::default() {
            self.prepared = true;
            self.agent_ready = true;
            self.awaiting_shortened = true;
            self.fresh_conversation = true;
        }
    }

    fn next_waiting(&mut self, item: Item) -> Waiting {
        self.seq += 1;
        Waiting {
            item,
            seq: self.seq,
        }
    }

    fn accept(&mut self, item: &Item) {
        self.seen.insert(item.id.clone());
        let w = self.next_waiting(item.clone());
        self.waiting.push(w);
    }

    /// The way a message is given in: its urgency, lowered step by step to what the program has, at the least a wake.
    fn lowered(&self, urgency: Urgency) -> Urgency {
        [Urgency::Interrupt, Urgency::Urgent, Urgency::Steer]
            .into_iter()
            .filter(|w| rank(*w) <= rank(urgency))
            .find(|w| self.ways.contains(w))
            .unwrap_or(Urgency::Wake)
    }

    fn can_give(&self) -> bool {
        self.begun
            && self.agent_ready
            && !self.over
            && !self.stopping
            && self.ending.is_none()
            && self.on_way.is_none()
    }

    /// What goes next: guidance first, then the more urgent, then the oldest. A running turn takes only what can join it.
    fn pick(&self) -> Option<Item> {
        if !self.can_give() {
            return None;
        }
        self.waiting
            .iter()
            .filter(|w| !self.refused.contains(&w.item.id))
            .filter(|w| w.item.guidance || !self.awaiting_shortened)
            .filter(|w| {
                !self.turn_running
                    || rank(w.item.urgency) >= rank(Urgency::Steer) && !w.item.guidance
            })
            .min_by_key(|w| {
                (
                    !w.item.guidance,
                    std::cmp::Reverse(rank(w.item.urgency)),
                    w.item.accepted,
                    w.seq,
                )
            })
            .map(|w| w.item.clone())
    }

    fn run_ended(
        &self,
        run: &str,
        how: Ending,
        code: i32,
        signal: i32,
        goes_on_as: &str,
        differs: Vec<String>,
    ) -> RunEnded {
        // An end that was asked for, and a word that says only "lost" or "killed": the run knows why it was to end.
        let how = match (how, &self.ending) {
            (Ending::RunnerLost | Ending::Killed, Some(asked)) => asked.why,
            (how, _) => how,
        };
        RunEnded {
            run: if self.name.is_empty() {
                run.to_owned()
            } else {
                self.name.clone()
            },
            how,
            code,
            signal,
            until: self
                .limit_until
                .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH),
            differs,
            goes_on_as: goes_on_as.to_owned(),
            unanswered: self.handed.clone(),
            cut_on_purpose: self.stopping,
            on_its_way: self
                .on_way
                .as_ref()
                .map(|w| w.item.id.clone())
                .unwrap_or_default(),
            turn_completed: self.turn_completed,
            turn_cut: self.turn_cut || self.turn_running,
        }
    }

    // ---- what the run answers to the outside

    /// How an ask ended, for the door that reports it; none if there is no such ask or it is open.
    pub fn ask_ended(&self, call: &str) -> Option<AskEnded> {
        self.asks.get(call).and_then(|a| a.ended.clone())
    }

    /// Whether the run is over.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The ids handed over and not answered.
    pub fn unanswered(&self) -> &[String] {
        &self.handed
    }

    /// The ids that wait, in the order in which they would go.
    pub fn waiting(&self) -> Vec<String> {
        let mut at: Vec<&Waiting> = self.waiting.iter().collect();
        at.sort_by_key(|w| {
            (
                !w.item.guidance,
                std::cmp::Reverse(rank(w.item.urgency)),
                w.item.accepted,
                w.seq,
            )
        });
        at.into_iter().map(|w| w.item.id.clone()).collect()
    }

    // ---- commands

    /// BeginRun.
    pub fn begin(&self, cmd: &BeginRun) -> Result<Vec<RunEvent>, BeginRunRefuses> {
        if self.over {
            return Err(RunIsOver {}.into());
        }
        if self.begun {
            return Err(AlreadyBegun {}.into());
        }
        let mut tx = Tx::new(self);
        tx.push(RunBegun {
            launch: cmd.launch.clone(),
            took_over: cmd.took_over.clone(),
        });
        if self.stopping {
            let ended = tx
                .state
                .run_ended("", Ending::Stopped, 0, 0, "", Vec::new());
            tx.push(ended);
        }
        Ok(tx.done())
    }

    /// PostMessage.
    pub fn post(&self, cmd: &PostMessage) -> Result<Vec<RunEvent>, RunIsOver> {
        if self.over {
            return Err(RunIsOver {});
        }
        let mut tx = Tx::new(self);
        for item in &cmd.items {
            if tx.state.seen.contains(&item.id) {
                continue;
            }
            // Would it go at once? Ask a copy in which it waits.
            let mut probe = tx.state.clone();
            let interrupts =
                item.urgency == Urgency::Interrupt && probe.on_way.is_some() && probe.agent_ready;
            let displaced = if interrupts {
                probe.on_way.take()
            } else {
                None
            };
            probe.accept(item);
            if let Some(w) = displaced.clone() {
                probe.waiting.push(w);
                probe.refused.insert(w_id(&displaced));
            }
            let goes_now = probe.pick().is_some_and(|p| p.id == item.id) && {
                // An interrupt does not wait for the one on its way.
                interrupts || tx.state.on_way.is_none()
            };
            if goes_now {
                if interrupts {
                    tx.push(MessageNotTaken {
                        id: w_id(&displaced),
                        why: NotTaken::CannotBeTold,
                    });
                }
                tx.state.seen.insert(item.id.clone());
                let way = tx.state.lowered(item.urgency);
                tx.push(MessageHandedOver {
                    item: item.clone(),
                    way,
                    call: String::new(),
                });
            } else {
                tx.push(MessagePosted {
                    item: item.clone(),
                    complete: false,
                });
            }
        }
        // Guidance that came ends the wait of messages that are posted already.
        if cmd.items.iter().any(|i| i.guidance) {
            tx.hand_over("");
        }
        // None after a typed clear: the present guidance is complete, and what waited for it may go.
        if cmd.items.is_empty() && tx.state.awaiting_shortened {
            tx.push(MessagePosted {
                item: Item {
                    id: String::new(),
                    text: String::new(),
                    urgency: Urgency::Wake,
                    guidance: false,
                    from: String::new(),
                    accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                },
                complete: true,
            });
            tx.hand_over("");
        }
        Ok(tx.done())
    }

    /// StopRun.
    pub fn stop(&self, _cmd: &StopRun) -> Result<Vec<RunEvent>, RunIsOver> {
        if self.over {
            return Err(RunIsOver {});
        }
        if self.stopping {
            return Ok(Vec::new());
        }
        let mut tx = Tx::new(self);
        tx.push(StopAsked {});
        Ok(tx.done())
    }

    /// EndRun.
    pub fn end(&self, cmd: &EndRun) -> Result<Vec<RunEvent>, RunIsOver> {
        if self.over {
            return Err(RunIsOver {});
        }
        // Sent again for a new version while the end waits for a turn: the time for that turn is over `[inferred]`.
        if let Some(asked) = self.ending.as_ref().filter(|e| !e.begun && !self.stopping) {
            if asked.why == Ending::Upgrade && cmd.why == Ending::Upgrade {
                return Ok(vec![EndBegun { why: cmd.why }.into()]);
            }
        }
        if self.stopping || self.ending.is_some() {
            return Ok(Vec::new());
        }
        let mut tx = Tx::new(self);
        tx.push(EndAsked {
            why: cmd.why,
            until: cmd.until,
        });
        tx.close_asks();
        // Only a clear and an incompatible upgrade wait for the turn that runs.
        let waits = matches!(cmd.why, Ending::Cleared | Ending::Upgrade) && tx.state.turn_running;
        if !waits {
            tx.push(EndBegun { why: cmd.why });
        }
        Ok(tx.done())
    }

    /// AskPermission.
    pub fn ask(&self, cmd: &AskPermission) -> Result<Vec<RunEvent>, RunIsOver> {
        if self.over {
            return Err(RunIsOver {});
        }
        if self.asks.contains_key(&cmd.call) {
            return Ok(Vec::new());
        }
        Ok(vec![AskRaised {
            call: cmd.call.clone(),
            tool: cmd.tool.clone(),
            input: cmd.input.clone(),
            options: cmd.options.clone(),
            when: cmd.when,
            until: cmd.until,
        }
        .into()])
    }

    /// SendMessage.
    pub fn send(&self, cmd: &SendMessage) -> Result<Vec<RunEvent>, RunIsOver> {
        if self.over {
            return Err(RunIsOver {});
        }
        if self.sent.contains(&cmd.id) {
            return Ok(Vec::new());
        }
        Ok(vec![MessageSent {
            run: self.name.clone(),
            to: cmd.to.clone(),
            id: cmd.id.clone(),
            text: cmd.text.clone(),
            urgency: cmd.urgency,
        }
        .into()])
    }

    // ---- facts: after the end none records anything

    fn live(&self) -> bool {
        self.begun && !self.over
    }

    /// RecordPrepared.
    pub fn prepared(&self, fact: &RecordPrepared) -> Vec<RunEvent> {
        if !self.live() || self.prepared {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        if fact.differs.is_empty() {
            let cut = fact
                .held
                .iter()
                .filter(|id| !fact.answered.contains(id))
                .cloned()
                .collect();
            tx.push(RunPrepared {
                run: self.name.clone(),
                servers: fact.servers.clone(),
                answered: fact.answered.clone(),
                cut,
            });
        } else {
            let ended =
                tx.state
                    .run_ended("", Ending::ServerDiffers, 0, 0, "", fact.differs.clone());
            tx.push(ended);
        }
        tx.done()
    }

    /// RecordAgentStarted.
    pub fn agent_started(&self, fact: &RecordAgentStarted) -> Vec<RunEvent> {
        if !self.live() || !self.prepared || self.agent_ready {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(AgentStarted {
            run: self.name.clone(),
            conversation: fact.conversation.clone(),
            pid: fact.pid,
            process_started: fact.process_started.clone(),
        });
        tx.hand_over("");
        tx.done()
    }

    /// RecordMessageGiven.
    pub fn message_given(&self, fact: &RecordMessageGiven) -> Vec<RunEvent> {
        if !self.live() || self.on_way.as_ref().is_none_or(|w| w.item.id != fact.id) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(MessageGiven {});
        tx.hand_over("");
        tx.done()
    }

    /// RecordMessageNotTaken.
    pub fn message_not_taken(&self, fact: &RecordMessageNotTaken) -> Vec<RunEvent> {
        if !self.live() || self.on_way.as_ref().is_none_or(|w| w.item.id != fact.id) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(MessageNotTaken {
            id: fact.id.clone(),
            why: fact.why,
        });
        tx.hand_over("");
        tx.done()
    }

    /// RecordReadyForHandOver. A repeated call gets the same answer, and records nothing.
    pub fn ready_for_hand_over(&self, fact: &RecordReadyForHandOver) -> Vec<RunEvent> {
        if !self.live() || (!fact.call.is_empty() && fact.call == self.hook) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        // The agent takes a prompt: what it refused is offered again.
        tx.state.refused.clear();
        tx.hand_over(&fact.call);
        tx.begin_end_if_due();
        tx.done()
    }

    /// RecordTurnStarted.
    pub fn turn_started(&self, fact: &RecordTurnStarted) -> Vec<RunEvent> {
        if !self.live() {
            return Vec::new();
        }
        let first_words = !fact.typed.is_empty()
            && self.title.is_empty()
            && !self.typed_seen
            && self.fresh_conversation;
        let turn = if self.turn_running {
            self.turn
        } else {
            self.turn + 1
        };
        vec![TurnStarted {
            run: self.name.clone(),
            turn,
            took: fact.took.clone(),
            typed: fact.typed.clone(),
            first_words,
        }
        .into()]
    }

    /// RecordTurnEnded.
    pub fn turn_ended(&self, fact: &RecordTurnEnded) -> Vec<RunEvent> {
        if !self.live() || !self.turn_running {
            return Vec::new();
        }
        let settling =
            matches!(fact.how, TurnHow::Completed | TurnHow::Interrupted) && !fact.goes_on;
        let mut tx = Tx::new(self);
        tx.push(TurnEnded {
            run: self.name.clone(),
            turn: self.turn,
            how: fact.how,
            settles: if settling {
                self.handed.clone()
            } else {
                Vec::new()
            },
            text: fact.text.clone(),
            goes_on: fact.goes_on,
        });
        tx.close_asks();
        if !fact.goes_on {
            tx.begin_end_if_due();
            if settling {
                tx.hand_over("");
            }
        }
        tx.done()
    }

    /// RecordConversationShortened.
    pub fn conversation_shortened(&self, fact: &RecordConversationShortened) -> Vec<RunEvent> {
        if !self.live() {
            return Vec::new();
        }
        let lost = fact
            .lost
            .iter()
            .filter(|id| self.guidance.iter().any(|(g, held)| *held && &g.id == *id))
            .cloned()
            .collect();
        let mut tx = Tx::new(self);
        tx.push(ConversationShortened { lost });
        tx.hand_over("");
        tx.done()
    }

    /// RecordTitle.
    pub fn title(&self, fact: &RecordTitle) -> Vec<RunEvent> {
        if !self.live() || fact.title.is_empty() || fact.title == self.title {
            return Vec::new();
        }
        vec![TitleMade {
            run: self.name.clone(),
            title: fact.title.clone(),
        }
        .into()]
    }

    /// RecordModelChosen.
    pub fn model_chosen(&self, fact: &RecordModelChosen) -> Vec<RunEvent> {
        let same_effort = fact.effort.is_empty() || fact.effort == self.effort;
        if !self.live() || fact.model.is_empty() || (fact.model == self.model && same_effort) {
            return Vec::new();
        }
        vec![ModelChosen {
            run: self.name.clone(),
            model: fact.model.clone(),
            effort: fact.effort.clone(),
        }
        .into()]
    }

    /// RecordLimitReached.
    pub fn limit_reached(&self, fact: &RecordLimitReached) -> Vec<RunEvent> {
        if !self.live() {
            return Vec::new();
        }
        vec![LimitReached { until: fact.until }.into()]
    }

    fn open(&self, call: &str) -> bool {
        self.live() && self.asks.get(call).is_some_and(|a| a.ended.is_none())
    }

    /// RecordAskAnswered.
    pub fn ask_answered(&self, fact: &RecordAskAnswered) -> Vec<RunEvent> {
        if !self.open(&fact.call) {
            return Vec::new();
        }
        vec![AskEnded {
            call: fact.call.clone(),
            how: AskHow::Answered,
            option: fact.option.clone(),
            who: fact.who,
        }
        .into()]
    }

    /// RecordAskOverdue.
    pub fn ask_overdue(&self, fact: &RecordAskOverdue) -> Vec<RunEvent> {
        if !self.open(&fact.call) {
            return Vec::new();
        }
        vec![AskEnded {
            call: fact.call.clone(),
            how: AskHow::Declined,
            option: String::new(),
            who: Who::Process,
        }
        .into()]
    }

    /// RecordRunEnded.
    pub fn run_over(&self, fact: &RecordRunEnded) -> Vec<RunEvent> {
        if self.over {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.close_asks();
        let ended = tx.state.run_ended(
            &fact.run,
            fact.how,
            fact.code,
            fact.signal,
            &fact.goes_on_as,
            Vec::new(),
        );
        tx.push(ended);
        tx.done()
    }
}

fn w_id(w: &Option<Waiting>) -> String {
    w.as_ref().map(|w| w.item.id.clone()).unwrap_or_default()
}

/// The generated `Emits` of a handler, from the events that the decision recorded, in order.
macro_rules! emits {
    ($emits:ident, $($event:ident),+) => {
        |events: Vec<RunEvent>| {
            $emits::Each(
                events
                    .into_iter()
                    .filter_map(|event| match event {
                        $(RunEvent::$event(inner) => Some($emits::from(inner)),)+
                        _ => None,
                    })
                    .collect(),
            )
        }
    };
}

impl Run for DefaultRun {
    fn begin_run(
        &self,
        cmd: &BeginRun,
        _: &Context,
    ) -> Result<BeginRunEmits<Self>, Failed<BeginRunRefuses>> {
        self.begin(cmd)
            .map(emits!(BeginRunEmits, RunBegun, RunEnded))
            .map_err(Failed::from)
    }
    fn post_message(
        &self,
        cmd: &PostMessage,
        _: &Context,
    ) -> Result<PostMessageEmits<Self>, Failed<RunIsOver>> {
        self.post(cmd)
            .map(emits!(
                PostMessageEmits,
                MessagePosted,
                MessageHandedOver,
                MessageNotTaken
            ))
            .map_err(Failed::from)
    }
    fn stop_run(
        &self,
        cmd: &StopRun,
        _: &Context,
    ) -> Result<StopRunEmits<Self>, Failed<RunIsOver>> {
        self.stop(cmd)
            .map(emits!(StopRunEmits, StopAsked))
            .map_err(Failed::from)
    }
    fn end_run(&self, cmd: &EndRun, _: &Context) -> Result<EndRunEmits<Self>, Failed<RunIsOver>> {
        self.end(cmd)
            .map(emits!(EndRunEmits, EndAsked, AskEnded, EndBegun))
            .map_err(Failed::from)
    }
    fn ask_permission(
        &self,
        cmd: &AskPermission,
        _: &Context,
    ) -> Result<AskPermissionEmits<Self>, Failed<RunIsOver>> {
        self.ask(cmd)
            .map(emits!(AskPermissionEmits, AskRaised))
            .map_err(Failed::from)
    }
    fn send_message(
        &self,
        cmd: &SendMessage,
        _: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<RunIsOver>> {
        self.send(cmd)
            .map(emits!(SendMessageEmits, MessageSent))
            .map_err(Failed::from)
    }
    fn record_prepared(&self, f: &RecordPrepared, _: &Context) -> Result<RecordPreparedEmits, Bug> {
        Ok(emits!(RecordPreparedEmits, RunPrepared, RunEnded)(
            self.prepared(f),
        ))
    }
    fn record_agent_started(
        &self,
        f: &RecordAgentStarted,
        _: &Context,
    ) -> Result<RecordAgentStartedEmits, Bug> {
        Ok(emits!(
            RecordAgentStartedEmits,
            AgentStarted,
            MessageHandedOver
        )(self.agent_started(f)))
    }
    fn record_message_given(
        &self,
        f: &RecordMessageGiven,
        _: &Context,
    ) -> Result<RecordMessageGivenEmits, Bug> {
        Ok(emits!(
            RecordMessageGivenEmits,
            MessageGiven,
            MessageHandedOver
        )(self.message_given(f)))
    }
    fn record_message_not_taken(
        &self,
        f: &RecordMessageNotTaken,
        _: &Context,
    ) -> Result<RecordMessageNotTakenEmits, Bug> {
        Ok(emits!(
            RecordMessageNotTakenEmits,
            MessageNotTaken,
            MessageHandedOver
        )(self.message_not_taken(f)))
    }
    fn record_ready_for_hand_over(
        &self,
        f: &RecordReadyForHandOver,
        _: &Context,
    ) -> Result<RecordReadyForHandOverEmits, Bug> {
        Ok(emits!(
            RecordReadyForHandOverEmits,
            MessageHandedOver,
            EndBegun
        )(self.ready_for_hand_over(f)))
    }
    fn record_turn_started(
        &self,
        f: &RecordTurnStarted,
        _: &Context,
    ) -> Result<RecordTurnStartedEmits, Bug> {
        Ok(emits!(RecordTurnStartedEmits, TurnStarted)(
            self.turn_started(f),
        ))
    }
    fn record_turn_ended(
        &self,
        f: &RecordTurnEnded,
        _: &Context,
    ) -> Result<RecordTurnEndedEmits, Bug> {
        Ok(emits!(
            RecordTurnEndedEmits,
            TurnEnded,
            AskEnded,
            EndBegun,
            MessageHandedOver
        )(self.turn_ended(f)))
    }
    fn record_conversation_shortened(
        &self,
        f: &RecordConversationShortened,
        _: &Context,
    ) -> Result<RecordConversationShortenedEmits, Bug> {
        Ok(emits!(
            RecordConversationShortenedEmits,
            ConversationShortened,
            MessageHandedOver
        )(self.conversation_shortened(f)))
    }
    fn record_title(&self, f: &RecordTitle, _: &Context) -> Result<RecordTitleEmits, Bug> {
        Ok(emits!(RecordTitleEmits, TitleMade)(self.title(f)))
    }
    fn record_model_chosen(
        &self,
        f: &RecordModelChosen,
        _: &Context,
    ) -> Result<RecordModelChosenEmits, Bug> {
        Ok(emits!(RecordModelChosenEmits, ModelChosen)(
            self.model_chosen(f),
        ))
    }
    fn record_limit_reached(
        &self,
        f: &RecordLimitReached,
        _: &Context,
    ) -> Result<RecordLimitReachedEmits, Bug> {
        Ok(emits!(RecordLimitReachedEmits, LimitReached)(
            self.limit_reached(f),
        ))
    }
    fn record_ask_answered(
        &self,
        f: &RecordAskAnswered,
        _: &Context,
    ) -> Result<RecordAskAnsweredEmits, Bug> {
        Ok(emits!(RecordAskAnsweredEmits, AskEnded)(
            self.ask_answered(f),
        ))
    }
    fn record_ask_overdue(
        &self,
        f: &RecordAskOverdue,
        _: &Context,
    ) -> Result<RecordAskOverdueEmits, Bug> {
        Ok(emits!(RecordAskOverdueEmits, AskEnded)(self.ask_overdue(f)))
    }
    fn record_run_ended(
        &self,
        f: &RecordRunEnded,
        _: &Context,
    ) -> Result<RecordRunEndedEmits, Bug> {
        Ok(emits!(RecordRunEndedEmits, AskEnded, RunEnded)(
            self.run_over(f),
        ))
    }

    fn apply_run_begun(s: &mut Self, e: &RunBegun, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_run_ended(s: &mut Self, e: &RunEnded, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_message_posted(s: &mut Self, e: &MessagePosted, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_message_handed_over(s: &mut Self, e: &MessageHandedOver, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_message_not_taken(s: &mut Self, e: &MessageNotTaken, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_stop_asked(s: &mut Self, e: &StopAsked, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_end_asked(s: &mut Self, e: &EndAsked, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_ask_ended(s: &mut Self, e: &AskEnded, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_end_begun(s: &mut Self, e: &EndBegun, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_ask_raised(s: &mut Self, e: &AskRaised, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_message_sent(s: &mut Self, e: &MessageSent, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_run_prepared(s: &mut Self, e: &RunPrepared, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_agent_started(s: &mut Self, e: &AgentStarted, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_message_given(s: &mut Self, e: &MessageGiven, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_turn_started(s: &mut Self, e: &TurnStarted, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_turn_ended(s: &mut Self, e: &TurnEnded, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_conversation_shortened(s: &mut Self, e: &ConversationShortened, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_title_made(s: &mut Self, e: &TitleMade, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_model_chosen(s: &mut Self, e: &ModelChosen, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
    fn apply_limit_reached(s: &mut Self, e: &LimitReached, _: &PageContext<'_>) {
        s.fold(&e.clone().into());
    }
}

#[cfg(test)]
#[path = "default_run.test.rs"]
mod tests;

/// This crate's en-US messages, under the name that the codes of its refusals begin with.
pub const EN_US: (&str, &str) = (
    "ctxloom-next-run-v2",
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every refusal, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn angzarr_embedded::coded_diagnostic::Diagnostic>> {
    vec![Box::new(AlreadyBegun {}), Box::new(RunIsOver {})]
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn the_catalog_has_a_message_for_every_refusal_and_no_other() {
        assert_eq!(
            angzarr_embedded::coded_diagnostic::catalog::check(
                EN_US.0,
                EN_US.1,
                &diagnostic_samples()
            ),
            vec![]
        );
    }
}
