//! DefaultRun: the state of one run and what it decides. Every decision here is a pure function of the state and the
//! input, returning the events it records; every `apply_*` only calls the one fold that the same events go through in a
//! test. Which message goes next is `worker_rules::Mailbox`'s, never decided a second time here.

use std::collections::BTreeMap;

use worker_rules::{Accepted, Mailbox, MessageId, Turn};

use crate::domain::*;
use words::domain::{Ending, Text, TurnEnd, Way};

/// One run: what it was launched with, where its messages are, whether a turn runs, and whether it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultRun {
    begun: bool,
    ways: Vec<worker_rules::Way>,
    agent_ready: bool,
    turn: Turn,
    /// Given in the turn that runs, in the order given.
    in_turn: Vec<MessageId>,
    /// The turn that runs began with a hand-over and no turn start was seen since.
    unconfirmed: bool,
    mail: Mailbox,
    stopping: bool,
    /// A clear was asked: nothing more is handed over, and the run ends as cleared when no turn runs.
    clearing: bool,
    /// The agent is to be ended for the clear now.
    clear_due: bool,
    /// A turn met the provider's usage limit: the agent ends (or waits it out by itself and says so), and is given nothing more.
    limited: bool,
    over: Option<Ending>,
    /// When the limit that the program waits out lifts, as it named it (0: none), until a turn ends: told once, not again.
    limit_waiting: Option<i64>,
    /// Turns that have ended in this run.
    turns_ended: u32,
    /// Bytes of the open turn's text recorded as pieces.
    piece_bytes: u64,
    /// The digests of the guidance that hooks gave and the agent's conversation holds, as last recorded.
    guidance: Vec<String>,
    /// The permission asks of this run by call: what the program may be answered, and how each ended, once.
    asks: BTreeMap<String, Ask>,
}

/// One ask of the run. What the program sent is in the event; only what a decision needs is kept here.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    options: Vec<String>,
    ended: Option<(AskEnd, String)>,
}

/// The most bytes of one turn that are recorded as pieces. [inferred] The turn's end holds the whole text, so the pieces are only
/// what lets the text be read before the end, or after a runner that was lost in the turn: a turn that writes more is read whole
/// when it ends.
pub const PIECE_LIMIT: usize = 256 * 1024;

impl Default for DefaultRun {
    fn default() -> Self {
        Self {
            begun: false,
            ways: Vec::new(),
            agent_ready: false,
            turn: Turn::None,
            in_turn: Vec::new(),
            unconfirmed: false,
            mail: Mailbox::default(),
            stopping: false,
            clearing: false,
            clear_due: false,
            limited: false,
            over: None,
            limit_waiting: None,
            turns_ended: 0,
            piece_bytes: 0,
            guidance: Vec::new(),
            asks: BTreeMap::new(),
        }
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

    /// Folds one event. The only place where the state changes, so that a test and the store fold alike.
    pub fn fold(&mut self, event: &RunEvent) {
        match event {
            RunEvent::RunBegun(e) => {
                self.begun = true;
                self.ways = e
                    .loadout
                    .ways
                    .iter()
                    .map(|w| worker_rules::Way::from_wire(i32::from(*w)))
                    .collect();
                for text in &e.texts {
                    self.accept(text);
                }
                self.take(&e.taken, &e.answered);
            }
            RunEvent::MessagePosted(e) => self.accept(&e.text),
            RunEvent::MessageHandedOver(e) => self.give(e),
            RunEvent::StopAsked(_) => self.stopping = true,
            RunEvent::ClearAsked(_) => self.clearing = true,
            RunEvent::ClearDue(_) => self.clear_due = true,
            RunEvent::AgentStarted(_) => self.agent_ready = true,
            RunEvent::TurnStarted(e) => {
                // A turn is evidence of an agent; and an agent that takes a prompt is offered what it refused.
                self.agent_ready = true;
                self.turn = Turn::Running;
                self.unconfirmed = false;
                for m in e.messages.iter().map(|m| MessageId::from(m.as_str())) {
                    if !self.in_turn.contains(&m) {
                        self.in_turn.push(m);
                    }
                }
                self.mail.answered(&[]);
            }
            RunEvent::TextWritten(e) => self.piece_bytes = e.offset + e.text.len() as u64,
            RunEvent::TurnEnded(e) => {
                self.agent_ready = true;
                self.turns_ended += 1;
                self.piece_bytes = 0;
                let ids: Vec<MessageId> = e
                    .messages
                    .iter()
                    .map(|m| MessageId::from(m.as_str()))
                    .collect();
                // The end of a turn that an interrupt cut comes late and names the cut turn's messages: it ends no other.
                // A turn that names some of what was given ends: a program that is idle says so, and what it did not name is not
                // known to be answered (a terminal's steer that was read inside a tool has no hook), which must not keep a turn
                // alive for ever. The mailbox keeps what was not named as given, and a refusal that comes late is offered again.
                if ids.is_empty()
                    || self.in_turn.is_empty()
                    || ids.iter().any(|m| self.in_turn.contains(m))
                {
                    self.in_turn.retain(|m| !ids.contains(m));
                    // What the end did not name is in a turn that goes on only when the program says so (it carries a message that
                    // was given while the turn ran into a next turn of its own): otherwise nothing will name it, and it keeps
                    // no turn alive.
                    if !(e.goes_on && !ids.is_empty() && !self.in_turn.is_empty()) {
                        self.turn = Turn::None;
                        self.in_turn.clear();
                        self.unconfirmed = false;
                    }
                }
                match e.how {
                    // A usage limit answers nothing and fails nothing: what was given stays given.
                    TurnEnd::Limit => {
                        self.limited = true;
                        self.mail.answered(&[]);
                    }
                    _ => self.mail.answered(&ids),
                }
                self.limit_waiting = None;
            }
            RunEvent::MessageRefused(e) => {
                let id = MessageId::from(e.message.as_str());
                self.mail.refused(&id);
                self.not_in_turn(&id);
            }
            RunEvent::MessageMaybeGiven(e) => {
                self.not_in_turn(&MessageId::from(e.message.as_str()))
            }
            RunEvent::LimitWaiting(e) => self.limit_waiting = Some(e.until),
            RunEvent::GuidanceGiven(e) => self.guidance.clone_from(&e.held),
            RunEvent::PermissionAsked(e) => {
                self.asks.entry(e.call.clone()).or_insert_with(|| Ask {
                    options: e.options.clone(),
                    ended: None,
                });
            }
            RunEvent::PermissionEnded(e) => {
                if let Some(ask) = self.asks.get_mut(&e.call) {
                    ask.ended.get_or_insert((e.how, e.option.clone()));
                }
            }
            RunEvent::RunOver(e) => {
                // An agent that died in its turn records no end of it: the run's end is the end of the turn.
                self.over = Some(e.ending);
                self.turn = Turn::None;
                self.in_turn.clear();
                self.unconfirmed = false;
            }
        }
    }

    /// What the agent's conversation held at the start: given, in the turn that goes on with them (`taken`) or answered by the
    /// turn that is over (`answered`). The run has no agent yet, and none is assumed by this.
    fn take(&mut self, taken: &[String], answered: &[Answered]) {
        let given = |run: &mut Self, ids: &[String]| -> Vec<MessageId> {
            ids.iter()
                .map(|m| MessageId::from(m.as_str()))
                .filter(|id| run.mail.given(id))
                .collect()
        };
        let goes_on = given(self, taken);
        if !goes_on.is_empty() {
            self.turn = Turn::Running;
            self.unconfirmed = false;
            self.in_turn.extend(goes_on);
        }
        let ids: Vec<String> = answered.iter().flat_map(|a| a.messages.clone()).collect();
        let over = given(self, &ids);
        self.mail.answered(&over);
    }

    fn accept(&mut self, text: &Text) {
        let id = MessageId::from(text.id.as_str());
        self.mail.accept(
            id,
            worker_rules::Way::from_wire(i32::from(text.way)),
            text.retry,
        );
    }

    fn give(&mut self, handed: &MessageHandedOver) {
        let id = MessageId::from(handed.message.as_str());
        let cuts = handed.way == Way::Interrupt && self.turn == Turn::Running;
        if cuts {
            self.mail.turn_cut();
            self.in_turn.clear();
        }
        if self.mail.given(&id) {
            if self.turn == Turn::None || cuts {
                // The agent has not said that a turn began: until it does, a refusal of this message ends it again.
                self.turn = Turn::Running;
                self.unconfirmed = true;
                self.in_turn.clear();
            }
            self.in_turn.push(id);
        }
    }

    /// A message that was handed over began no turn, as far as is known: the turn it was thought to begin is not running.
    fn not_in_turn(&mut self, id: &MessageId) {
        self.in_turn.retain(|m| m != id);
        if self.in_turn.is_empty() && self.unconfirmed {
            self.turn = Turn::None;
            self.unconfirmed = false;
        }
    }

    /// The hand-overs that follow `events`, decided on the state they leave: every message that may be given now, in the
    /// mailbox's order, each decided on the state the one before left.
    fn then_hand_over(&self, mut events: Vec<RunEvent>) -> Vec<RunEvent> {
        let mut after = self.clone();
        for e in &events {
            after.fold(e);
        }
        // The turn that an ask waited in is over: nobody is left to hear the answer.
        if after.turn == Turn::None && events.iter().any(|e| matches!(e, RunEvent::TurnEnded(_))) {
            after.close_asks(&mut events);
        }
        while let Some(next) = after.next_hand_over() {
            // A hand-over that interrupts cuts the turn, and with it the asks that waited in it.
            if next.way == Way::Interrupt && after.turn == Turn::Running {
                after.close_asks(&mut events);
            }
            let next = RunEvent::from(next);
            after.fold(&next);
            events.push(next);
        }
        // A clear that was asked while a turn ran is due when that turn has ended, and for a run that has none, at once. Not before
        // the run has begun: a clear that reaches the run between its opening and its begin would be handled for good with no agent to
        // end, and the agent the begin starts would be given nothing. The begin decides it again, once the run is begun.
        if after.begun
            && after.clearing
            && !after.clear_due
            && !after.stopping
            && after.over.is_none()
            && after.turn == Turn::None
            && after.mail.unanswered().is_empty()
        {
            events.push(ClearDue {}.into());
        }
        // Each hand-over of this decision names the ones after it: the acting side knows of all of them from the first.
        let decided: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::MessageHandedOver(h) => Some(h.message.clone()),
                _ => None,
            })
            .collect();
        let mut at = 0;
        for event in &mut events {
            if let RunEvent::MessageHandedOver(h) = event {
                at += 1;
                h.following = decided[at..].to_vec();
            }
        }
        events
    }

    /// Ends every ask that is open, as closed with its turn: each is recorded once, in the order of its call.
    fn close_asks(&mut self, events: &mut Vec<RunEvent>) {
        let open: Vec<String> = self
            .asks
            .iter()
            .filter(|(_, ask)| ask.ended.is_none())
            .map(|(call, _)| call.clone())
            .collect();
        for call in open {
            let ended = RunEvent::from(PermissionEnded {
                call,
                how: AskEnd::Closed,
                option: String::new(),
            });
            self.fold(&ended);
            events.push(ended);
        }
    }

    /// The message that may be given now, if any. Everything that may join the running turn may; an interrupt may not while
    /// the turn that a hand-over began is not confirmed, so that a second interrupt never cuts the first before the agent has
    /// seen it, and the messages behind it wait their turn.
    pub(crate) fn next_hand_over(&self) -> Option<MessageHandedOver> {
        if !self.agent_ready
            || self.stopping
            || self.clearing
            || self.limited
            || self.over.is_some()
        {
            return None;
        }
        let offer = self.mail.next(self.turn, &self.ways)?;
        if offer.way == worker_rules::Way::Interrupt
            && self.turn == Turn::Running
            && self.unconfirmed
        {
            return None;
        }
        Some(MessageHandedOver {
            message: offer.id.to_string(),
            way: Way::try_from(offer.way.to_wire()).unwrap_or(Way::Wake),
            following: Vec::new(),
        })
    }

    /// The run begins. A message that the agent's conversation holds (`taken`, among the texts) is given already: nothing gives
    /// it again, and the turn that took it either goes on (the agent says when it ends) or is over, and answered them. A name
    /// that is no text of the order is no message.
    pub fn begin(&self, cmd: &BeginRun) -> Result<Vec<RunEvent>, AlreadyBegun> {
        if self.begun {
            return Err(AlreadyBegun {});
        }
        let begun = RunBegun {
            stopped: self.stopping,
            worker: cmd.worker.clone(),
            loadout: cmd.loadout.clone(),
            resume: cmd.resume.clone(),
            protocol: cmd.protocol,
            texts: cmd.texts.clone(),
            taken: taken_of(&cmd.texts, &cmd.taken),
            answered: cmd
                .answered
                .iter()
                .map(|a| Answered {
                    messages: taken_of(&cmd.texts, &a.messages),
                    text: a.text.clone(),
                })
                .filter(|a| !a.messages.is_empty())
                .collect(),
        };
        // A stop that was recorded first is not lost, and starts nothing: the run is begun and over as stopped, and nothing is given
        // to an agent that is not there. The record is the same whichever came first.
        if self.stopping && self.over.is_none() {
            return Ok(vec![
                begun.into(),
                RunOver {
                    ending: Ending::Stopped,
                    code: 0,
                    signal: 0,
                    detail: String::new(),
                }
                .into(),
            ]);
        }
        Ok(self.then_hand_over(vec![begun.into()]))
    }

    pub fn post(&self, cmd: &PostMessage) -> Result<Vec<RunEvent>, RunIsOver> {
        if let Some(ending) = self.over {
            return Err(RunIsOver { ending });
        }
        // The mailbox remembers every id it took in, so it knows a repeat; a copy of it is asked, so that this stays a question.
        let id = MessageId::from(cmd.text.id.as_str());
        if self.mail.clone().accept(id, worker_rules::Way::Wake, false) == Accepted::Known {
            return Ok(Vec::new());
        }
        // What waits is not decided on here: the runner says when it can take a hand-over (`ready_for_hand_over`), and the most
        // urgent of everything that waits by then goes first. A message that came later and is more urgent passes one that waits.
        Ok(vec![MessagePosted {
            text: cmd.text.clone(),
        }
        .into()])
    }

    /// The runner can take a hand-over: every message that may be given now, in the mailbox's order. Nothing when none may.
    pub fn ready_for_hand_over(&self) -> Vec<RunEvent> {
        self.then_hand_over(Vec::new())
    }

    /// A permission ask: kept once for each call. A repeat of a call is the same ask and records nothing. A run that is over holds
    /// no turn that could wait for an answer.
    pub fn ask(&self, cmd: &AskPermission) -> Result<Vec<RunEvent>, RunIsOver> {
        if let Some(ending) = self.over {
            return Err(RunIsOver { ending });
        }
        if self.asks.contains_key(&cmd.call) {
            return Ok(Vec::new());
        }
        Ok(vec![PermissionAsked {
            call: cmd.call.clone(),
            tool: cmd.tool.clone(),
            input: cmd.input.clone(),
            options: cmd.options.clone(),
            at: cmd.at,
            until: cmd.until,
        }
        .into()])
    }

    /// The person's answer. The run holds the turn, so it decides: an ask that ended before is refused, and says how. The same
    /// answer to an ask that was answered with it is no second answer.
    pub fn answer(&self, cmd: &AnswerPermission) -> Result<Vec<RunEvent>, AnswerPermissionRefuses> {
        let Some(ask) = self.asks.get(&cmd.call) else {
            return Err(NoSuchAsk {
                call: cmd.call.clone(),
            }
            .into());
        };
        match &ask.ended {
            Some((AskEnd::Answered, option)) if *option == cmd.option => return Ok(Vec::new()),
            Some((how, _)) => {
                return Err(AskEnded {
                    call: cmd.call.clone(),
                    how: *how,
                }
                .into())
            }
            None => {}
        }
        if !ask.options.contains(&cmd.option) {
            return Err(NotAnOption {
                call: cmd.call.clone(),
                option: cmd.option.clone(),
            }
            .into());
        }
        Ok(vec![PermissionEnded {
            call: cmd.call.clone(),
            how: AskEnd::Answered,
            option: cmd.option.clone(),
        }
        .into()])
    }

    /// Nobody answered in time. An ask that ended already stays as it ended: the decline is no event then.
    pub fn decline(&self, cmd: &DeclinePermission) -> Result<Vec<RunEvent>, NoSuchAsk> {
        match self.asks.get(&cmd.call) {
            None => Err(NoSuchAsk {
                call: cmd.call.clone(),
            }),
            Some(Ask { ended: Some(_), .. }) => Ok(Vec::new()),
            Some(_) => Ok(vec![PermissionEnded {
                call: cmd.call.clone(),
                how: AskEnd::Declined,
                option: String::new(),
            }
            .into()]),
        }
    }

    /// The calls of the asks that are open, and how each ended that ended.
    pub fn asks(&self) -> Vec<(String, Option<AskEnd>)> {
        self.asks
            .iter()
            .map(|(call, ask)| (call.clone(), ask.ended.as_ref().map(|(how, _)| *how)))
            .collect()
    }

    pub fn stop(&self) -> Vec<RunEvent> {
        // Accepted and recorded once: a run that ended, or is stopping, has nothing more to stop.
        if self.over.is_some() || self.stopping {
            Vec::new()
        } else {
            vec![StopAsked {}.into()]
        }
    }

    /// A clear, once: a run that ended, is stopping or is being cleared has nothing more to clear.
    pub fn clear(&self) -> Vec<RunEvent> {
        if self.over.is_some() || self.stopping || self.clearing {
            return Vec::new();
        }
        self.then_hand_over(vec![ClearAsked {}.into()])
    }

    pub fn agent_started(&self, fact: &RecordAgentStarted) -> Vec<RunEvent> {
        let started = AgentStarted {
            conversation: fact.conversation.clone(),
            pid: fact.pid,
            process_started: fact.process_started.clone(),
        };
        self.then_hand_over(vec![started.into()])
    }

    /// After the end a turn's start tells nobody anything (the worker's busy mark is over with the run): nothing is recorded.
    pub fn turn_started(&self, fact: &RecordTurnStarted) -> Vec<RunEvent> {
        if self.over.is_some() {
            return Vec::new();
        }
        self.then_hand_over(vec![TurnStarted {
            messages: fact.messages.clone(),
        }
        .into()])
    }

    pub fn turn_ended(&self, fact: &RecordTurnEnded) -> Vec<RunEvent> {
        let ended = TurnEnded {
            messages: fact.messages.clone(),
            how: fact.how,
            text: fact.text.clone(),
            turn: self.turns_ended + 1,
            pieces: self.piece_bytes,
            goes_on: fact.goes_on,
        };
        self.then_hand_over(vec![ended.into()])
    }

    /// A piece of the text of the turn that runs: recorded with its turn and offset, unless the run is over or the turn's pieces
    /// have reached [`PIECE_LIMIT`].
    pub fn text_written(&self, fact: &RecordText) -> Vec<RunEvent> {
        let kept = usize::try_from(self.piece_bytes).unwrap_or(usize::MAX);
        if self.over.is_some()
            || fact.text.is_empty()
            || kept.saturating_add(fact.text.len()) > PIECE_LIMIT
        {
            return Vec::new();
        }
        vec![TextWritten {
            turn: self.turns_ended + 1,
            offset: self.piece_bytes,
            text: fact.text.clone(),
        }
        .into()]
    }

    pub fn message_refused(&self, fact: &RecordMessageRefused) -> Vec<RunEvent> {
        self.then_hand_over(vec![MessageRefused {
            message: fact.message.clone(),
            why: fact.why.clone(),
        }
        .into()])
    }

    pub fn message_maybe_given(&self, fact: &RecordMessageMaybeGiven) -> Vec<RunEvent> {
        self.then_hand_over(vec![MessageMaybeGiven {
            message: fact.message.clone(),
            why: fact.why.clone(),
        }
        .into()])
    }

    /// A limit that the program waits out, once for each time it names: a run that is over, or that was told of it already, records
    /// nothing. [inferred] A repeat with a different time is recorded, since the provider moved it.
    pub fn limit_waiting(&self, fact: &RecordLimitWaiting) -> Vec<RunEvent> {
        if self.over.is_some() || self.limit_waiting == Some(fact.until) {
            return Vec::new();
        }
        vec![LimitWaiting { until: fact.until }.into()]
    }

    /// What hooks gave of the guidance, once for each change: a run that is over, or told what it holds already, records nothing.
    pub fn guidance_given(&self, fact: &RecordGuidanceGiven) -> Vec<RunEvent> {
        if self.over.is_some() || self.guidance == fact.held {
            return Vec::new();
        }
        vec![GuidanceGiven {
            held: fact.held.clone(),
        }
        .into()]
    }

    /// The end, once. After a stop was asked it is a stop, whatever the program did; what it did stays in the detail.
    pub fn run_over(&self, fact: &RecordRunOver) -> Vec<RunEvent> {
        if self.over.is_some() {
            return Vec::new();
        }
        // The end of an agent that was ended for a clear is the clear, whatever the program did; a crash before is none.
        let ending = match (self.stopping, self.clear_due) {
            (true, _) => Ending::Stopped,
            (false, true) => Ending::Cleared,
            (false, false) => fact.ending,
        };
        let mut events = vec![RunOver {
            ending,
            code: fact.code,
            signal: fact.signal,
            detail: fact.detail.clone(),
        }
        .into()];
        // The asks close before the end that closes them is recorded: a record of the end is the last of a run.
        let mut closing = Vec::new();
        let mut after = self.clone();
        after.close_asks(&mut closing);
        closing.append(&mut events);
        closing
    }

    /// How the run ended, if it did.
    pub fn ending(&self) -> Option<Ending> {
        self.over
    }
    /// What was given and has no answer: what a crash gives again.
    pub fn unanswered(&self) -> Vec<MessageId> {
        self.mail.unanswered()
    }
    /// What waits, in the order it would go.
    pub fn waiting(&self) -> Vec<MessageId> {
        self.mail.waiting()
    }
    /// Whether a turn runs, or something was given that no turn has answered: what an end for an upgrade lets finish first.
    pub fn in_a_turn(&self) -> bool {
        self.turn == Turn::Running || !self.mail.unanswered().is_empty()
    }
    pub fn turn(&self) -> Turn {
        self.turn
    }
}

/// The ids among `taken` that are texts of the order, in the order named, once each.
pub fn taken_of(texts: &[Text], taken: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for id in taken {
        if texts.iter().any(|t| t.id == *id) && !found.contains(id) {
            found.push(id.clone());
        }
    }
    found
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
        _ctx: &Context,
    ) -> Result<BeginRunEmits<Self>, Failed<AlreadyBegun>> {
        self.begin(cmd)
            .map(emits!(
                BeginRunEmits,
                RunBegun,
                MessageHandedOver,
                ClearDue,
                PermissionEnded,
                RunOver
            ))
            .map_err(Failed::from)
    }

    fn post_message(
        &self,
        cmd: &PostMessage,
        _ctx: &Context,
    ) -> Result<PostMessageEmits<Self>, Failed<RunIsOver>> {
        self.post(cmd)
            .map(emits!(PostMessageEmits, MessagePosted))
            .map_err(Failed::from)
    }

    fn stop_run(
        &self,
        _cmd: &StopRun,
        _ctx: &Context,
    ) -> Result<StopRunEmits<Self>, Failed<Unrefusable>> {
        Ok(emits!(StopRunEmits, StopAsked)(self.stop()))
    }

    fn clear_run(
        &self,
        _cmd: &ClearRun,
        _ctx: &Context,
    ) -> Result<ClearRunEmits<Self>, Failed<Unrefusable>> {
        Ok(emits!(ClearRunEmits, ClearAsked, ClearDue, PermissionEnded)(self.clear()))
    }

    fn record_agent_started(
        &self,
        fact: &RecordAgentStarted,
        _ctx: &Context,
    ) -> Result<RecordAgentStartedEmits, Bug> {
        Ok(emits!(
            RecordAgentStartedEmits,
            AgentStarted,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.agent_started(fact)))
    }

    fn record_turn_started(
        &self,
        fact: &RecordTurnStarted,
        _ctx: &Context,
    ) -> Result<RecordTurnStartedEmits, Bug> {
        Ok(emits!(
            RecordTurnStartedEmits,
            TurnStarted,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.turn_started(fact)))
    }

    fn record_turn_ended(
        &self,
        fact: &RecordTurnEnded,
        _ctx: &Context,
    ) -> Result<RecordTurnEndedEmits, Bug> {
        Ok(emits!(
            RecordTurnEndedEmits,
            TurnEnded,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.turn_ended(fact)))
    }

    fn record_text(&self, fact: &RecordText, _ctx: &Context) -> Result<RecordTextEmits, Bug> {
        Ok(emits!(RecordTextEmits, TextWritten)(
            self.text_written(fact),
        ))
    }

    fn record_message_refused(
        &self,
        fact: &RecordMessageRefused,
        _ctx: &Context,
    ) -> Result<RecordMessageRefusedEmits, Bug> {
        Ok(emits!(
            RecordMessageRefusedEmits,
            MessageRefused,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.message_refused(fact)))
    }

    fn record_message_maybe_given(
        &self,
        fact: &RecordMessageMaybeGiven,
        _ctx: &Context,
    ) -> Result<RecordMessageMaybeGivenEmits, Bug> {
        Ok(emits!(
            RecordMessageMaybeGivenEmits,
            MessageMaybeGiven,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.message_maybe_given(fact)))
    }

    fn record_guidance_given(
        &self,
        fact: &RecordGuidanceGiven,
        _ctx: &Context,
    ) -> Result<RecordGuidanceGivenEmits, Bug> {
        Ok(emits!(RecordGuidanceGivenEmits, GuidanceGiven)(
            self.guidance_given(fact),
        ))
    }

    fn record_limit_waiting(
        &self,
        fact: &RecordLimitWaiting,
        _ctx: &Context,
    ) -> Result<RecordLimitWaitingEmits, Bug> {
        Ok(emits!(RecordLimitWaitingEmits, LimitWaiting)(
            self.limit_waiting(fact),
        ))
    }

    fn record_ready_for_hand_over(
        &self,
        _fact: &RecordReadyForHandOver,
        _ctx: &Context,
    ) -> Result<RecordReadyForHandOverEmits, Bug> {
        Ok(emits!(
            RecordReadyForHandOverEmits,
            MessageHandedOver,
            ClearDue,
            PermissionEnded
        )(self.ready_for_hand_over()))
    }

    fn record_run_over(
        &self,
        fact: &RecordRunOver,
        _ctx: &Context,
    ) -> Result<RecordRunOverEmits, Bug> {
        Ok(emits!(RecordRunOverEmits, PermissionEnded, RunOver)(
            self.run_over(fact),
        ))
    }

    fn ask_permission(
        &self,
        cmd: &AskPermission,
        _ctx: &Context,
    ) -> Result<AskPermissionEmits<Self>, Failed<RunIsOver>> {
        self.ask(cmd)
            .map(emits!(AskPermissionEmits, PermissionAsked))
            .map_err(Failed::from)
    }

    fn answer_permission(
        &self,
        cmd: &AnswerPermission,
        _ctx: &Context,
    ) -> Result<AnswerPermissionEmits<Self>, Failed<AnswerPermissionRefuses>> {
        self.answer(cmd)
            .map(emits!(AnswerPermissionEmits, PermissionEnded))
            .map_err(Failed::from)
    }

    fn decline_permission(
        &self,
        cmd: &DeclinePermission,
        _ctx: &Context,
    ) -> Result<DeclinePermissionEmits<Self>, Failed<NoSuchAsk>> {
        self.decline(cmd)
            .map(emits!(DeclinePermissionEmits, PermissionEnded))
            .map_err(Failed::from)
    }

    fn apply_run_begun(state: &mut Self, event: &RunBegun, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_message_posted(state: &mut Self, event: &MessagePosted, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_message_handed_over(
        state: &mut Self,
        event: &MessageHandedOver,
        _page: &PageContext<'_>,
    ) {
        state.fold(&event.clone().into());
    }
    fn apply_stop_asked(state: &mut Self, event: &StopAsked, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_clear_asked(state: &mut Self, event: &ClearAsked, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_clear_due(state: &mut Self, event: &ClearDue, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_agent_started(state: &mut Self, event: &AgentStarted, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_turn_started(state: &mut Self, event: &TurnStarted, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_turn_ended(state: &mut Self, event: &TurnEnded, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_text_written(state: &mut Self, event: &TextWritten, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_message_refused(state: &mut Self, event: &MessageRefused, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_message_maybe_given(
        state: &mut Self,
        event: &MessageMaybeGiven,
        _page: &PageContext<'_>,
    ) {
        state.fold(&event.clone().into());
    }
    fn apply_guidance_given(state: &mut Self, event: &GuidanceGiven, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }

    fn apply_limit_waiting(state: &mut Self, event: &LimitWaiting, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_permission_asked(state: &mut Self, event: &PermissionAsked, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_permission_ended(state: &mut Self, event: &PermissionEnded, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
    fn apply_run_over(state: &mut Self, event: &RunOver, _page: &PageContext<'_>) {
        state.fold(&event.clone().into());
    }
}

#[cfg(test)]
#[path = "default_run.test.rs"]
mod tests;
