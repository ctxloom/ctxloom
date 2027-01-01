//! DefaultRun: the state of one run and what it decides, as `runs-design.md` says it. Every decision is a pure function of the state
//! and the input and returns the events it records; the fold is the one place where the state changes, so that a test and the store
//! fold alike. No clock, no thread, no I/O.

use std::collections::{BTreeMap, BTreeSet};

use loadout::guidance::{self as words, Due, Now};

use words_v2::domain::{Ending, Item, Kind, TurnHow, Urgency};
use worker_rules::MESSAGE_LIMIT;

use crate::domain::*;
use words_v2::{apply_by_fold, emits};

/// One ask: what the program may be answered, and how it ended.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    /// When its time is over: an answer recorded after that is too late, whether the ask was declined yet or not.
    until: angzarr_embedded::Timestamp,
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

/// A message that the program has and will take up by itself.
#[derive(Clone, Debug, PartialEq)]
struct Given {
    id: String,
    /// It was given as a steer: at a terminal, one that no prompt ever names is taken off with a later completed turn.
    steer: bool,
}

/// A turn that runs: at a terminal the program's id of its prompt, and the ids that it took.
#[derive(Clone, Debug, PartialEq)]
struct Running {
    prompt: String,
    took: Vec<String>,
}

/// Where a message is, as the page draws it (`runs-design.md`, "Each message is in one place"). A message that is answered is nowhere.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Waiting,
    OnItsWay,
    Given,
    Taken,
    Known,
}

/// One run: where each message is, the turns that run, the asks, and whether it is over. It is the only record of all this: a reactor
/// that acts for it keeps handles and nothing else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefaultRun {
    /// The run's own name, from its launch.
    name: String,
    /// The folder the agent works in: where the conversations that a message may be held in are found.
    directory: String,
    /// The worker as the program's ids are made with it: the session's name with its dot made an underscore.
    worker: String,
    /// The launch, kept from RunBegun until RunPrepared carries it on for the reactor, which has no fold; then let go.
    launch: Option<words_v2::domain::Launch>,
    begun: bool,
    prepared: bool,
    agent_ready: bool,
    over: bool,
    stopping: bool,
    ending: Option<EndWait>,
    /// A person types into the program: its turns and prompts are told by its hooks.
    terminal: bool,
    /// The run is a one-off request's: the end of its turn is the request's end.
    one_off: bool,
    ways: Vec<Urgency>,
    /// The calls of the hooks that were given guidance: a repeat of one records nothing, and the door answers it from the event.
    calls: BTreeSet<String>,
    seq: u64,
    /// Waiting: the agent has not been given it.
    waiting: Vec<Waiting>,
    /// What the agent has of the role's guidance from the start, in its system prompt: each block by name, with the content id of its text.
    /// No text is kept.
    from_start: BTreeMap<String, String>,
    /// What it was told by hooks, by name and content id; an empty id: told that the block no longer holds. What a hook gave counts before
    /// what the start gave.
    by_hooks: BTreeMap<String, String>,
    /// The blocks that a compaction took of by_hooks, until a hook gives them again: the only guidance that is due in the middle of a turn.
    taken: BTreeSet<String>,
    /// How far the parts of a long text have come.
    parts: Option<Parts>,
    /// The servers that the conversation's earlier start had and this has not, until the agent is told.
    gone: Vec<String>,
    /// On its way: handed over, and no report yet.
    on_way: Option<Waiting>,
    /// Given: the program has it and will take it up by itself.
    given: Vec<Given>,
    /// Of these, at a terminal: the steers that a turn began without naming them.
    passed_over: BTreeSet<String>,
    /// Known: the conversation holds it, and no turn has answered it.
    known: Vec<String>,
    /// The turns that run; none, no turn runs. At a child one, to which a message that joins is added.
    running: Vec<Running>,
    /// Waiting with "look first": it could not be told whether the program has it.
    looks: BTreeSet<String>,
    /// The program's ids of the conversations that this run has been in, for the look.
    conversations: Vec<String>,
    /// The first words of each message that came, by id: a turn that takes one has them as its first words.
    begin: BTreeMap<String, String>,
    /// Every id taken in, or named by a turn before it came, so that a repeat changes nothing.
    seen: BTreeSet<String>,
    /// Refused ones, offered again after the next turn's end.
    refused: BTreeSet<String>,
    /// An interrupt was asked for this turn, whose end then counts as cut on purpose.
    cut_asked: bool,
    /// The last turn met a usage limit: what waits is held until the next turn has ended.
    limit_held: bool,
    turn: u32,
    turn_completed: bool,
    turn_cut: bool,
    asks: BTreeMap<String, Ask>,
    title: String,
    model: String,
    effort: String,
    limit_until: Option<angzarr_embedded::Timestamp>,
    fresh_conversation: bool,
    typed_seen: bool,
}

/// The name that a person's message has: the one who asks a one-off request.
const PERSON: &str = "you";

/// The id of the request of a one-off session, which its run waits with, when the launch has no name for the session: else the name.
pub const REQUEST: &str = "request";

/// How much of a message is kept as its first words.
fn beginning(text: &str) -> String {
    text.chars().take(200).collect()
}

fn rank(urgency: Urgency) -> u8 {
    match urgency {
        Urgency::Wake => 1,
        Urgency::Steer => 2,
        Urgency::Urgent => 3,
        Urgency::Interrupt => 4,
    }
}

/// What of the room that the program gives one answer is kept back for what the program itself adds.
const ROOM_KEPT: usize = 200;

/// A list of held blocks as a map: name to content id.
fn held_map(list: &[Held]) -> BTreeMap<String, String> {
    list.iter()
        .map(|h| (h.name.clone(), h.id.clone()))
        .collect()
}

words_v2::tx!(DefaultRun, RunEvent);

impl Tx {
    /// Hands over what goes next, if anything can go; if an interrupt is all that waits and a turn runs, asks for the cut.
    fn hand_over(&mut self) {
        if let Some(item) = self.state.pick() {
            self.hand(item);
        }
    }

    /// Records the hand-over of `item`: the way it is given in and, if the program may hold it already, where to look first.
    fn hand(&mut self, item: Item) {
        let way = self.state.lowered(item.urgency);
        let look = if item.passed_before || self.state.looks.contains(&item.id) {
            self.state.conversations.clone()
        } else {
            Vec::new()
        };
        let directory = if look.is_empty() {
            String::new()
        } else {
            self.state.directory.clone()
        };
        self.push(MessageHandedOver {
            item,
            way,
            call: String::new(),
            look,
            directory,
            told: Vec::new(),
            parts: Parts::default(),
            servers_told: Vec::new(),
        });
    }

    /// An interrupt waits while a turn runs: the cut is asked for once for each turn.
    fn cut_if_needed(&mut self) {
        if self.state.interrupt_waits() {
            self.push(CutAsked {});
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
        let due = self.state.ending.as_ref().is_some_and(|e| !e.begun) && !self.state.turn_runs();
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
            RunEvent::AgentStarted(e) => {
                self.agent_ready = true;
                self.in_conversation(&e.conversation);
            }
            RunEvent::MessagePosted(e) => self.fold_posted(e),
            RunEvent::MessageHandedOver(e) => self.fold_handed_over(e),
            RunEvent::MessageGiven(e) => self.fold_given(e),
            RunEvent::MessageNotTaken(e) => self.fold_not_taken(e),
            RunEvent::CutAsked(_) => self.cut_asked = true,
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
            RunEvent::MessageSent(_) => {}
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
                self.asks.insert(
                    e.call.clone(),
                    Ask {
                        until: e.until,
                        ended: None,
                    },
                );
            }
            RunEvent::AskEnded(e) => {
                if let Some(a) = self.asks.get_mut(&e.call) {
                    a.ended = Some(e.clone());
                }
            }
            RunEvent::RunEnded(_) => self.over = true,
        }
    }

    /// The id of the message that the program's `name` stands for, if the run has it: a child names a message by its uuid, made of the
    /// worker and the id (`worker_rules::program_id`). A name that no message of the run has stays as it is.
    fn canon(&self, name: &str) -> String {
        self.begin
            .keys()
            .find(|id| worker_rules::program_id(&self.worker, id) == name)
            .cloned()
            .unwrap_or_else(|| name.to_owned())
    }

    /// Whether the run has this message already, by its id or by the uuid that a turn named it by before it came.
    fn knows(&self, id: &str) -> bool {
        self.seen.contains(id)
            || self
                .seen
                .contains(&worker_rules::program_id(&self.worker, id))
    }

    /// Whether a turn runs, as the program has said.
    fn turn_runs(&self) -> bool {
        !self.running.is_empty()
    }

    /// The conversation is one of those in which a message may be held.
    fn in_conversation(&mut self, id: &str) {
        if !id.is_empty() && !self.conversations.iter().any(|c| c == id) {
            self.conversations.push(id.to_owned());
        }
    }

    /// Whether a turn that runs has taken the message by the uuid that the program names it by, and the run has not had it by its id.
    fn named_by_uuid_only(&self, id: &str) -> bool {
        let uuid = worker_rules::program_id(&self.worker, id);
        !self.seen.contains(id) && self.running.iter().any(|r| r.took.contains(&uuid))
    }

    /// Posted: it waits; one that a turn that runs has taken already, by its uuid, is taken under its real id and waits for nothing.
    fn fold_posted(&mut self, e: &MessagePosted) {
        if self.named_by_uuid_only(&e.item.id) {
            let uuid = worker_rules::program_id(&self.worker, &e.item.id);
            self.seen.insert(e.item.id.clone());
            self.begin
                .insert(e.item.id.clone(), beginning(&e.item.text));
            for turn in &mut self.running {
                for taken in &mut turn.took {
                    if *taken == uuid {
                        taken.clone_from(&e.item.id);
                    }
                }
            }
            return;
        }
        self.accept(&e.item);
    }

    fn fold_prepared(&mut self, e: &RunPrepared) {
        self.prepared = true;
        self.launch = None;
        // A conversation that is gone on with has the system prompt it began with, and what hooks gave it: its file says so. Else the
        // agent has the launch's guidance.
        if e.from_conversation {
            self.from_start = held_map(&e.from_start);
            self.by_hooks = held_map(&e.by_hooks);
            self.parts = None;
        }
        self.gone.clone_from(&e.gone);
    }

    fn fold_handed_over(&mut self, e: &MessageHandedOver) {
        // Guidance is no message: it is not on its way, holds nothing up, is in no turn and answers nothing. The agent has it as the answer
        // to the hook whose call this is.
        if e.item.guidance {
            self.fold_guidance_told(e);
            return;
        }
        self.seen.insert(e.item.id.clone());
        self.begin
            .insert(e.item.id.clone(), beginning(&e.item.text));
        let at = self.waiting.iter().position(|w| w.item.id == e.item.id);
        let waiting = match at {
            Some(at) => self.waiting.remove(at),
            None => self.next_waiting(e.item.clone()),
        };
        self.on_way = Some(waiting);
    }

    /// What the agent was told with a hook's answer: each block by its name and content id (none: it no longer holds), how far the parts of
    /// a long text have come, and the servers that it was told are gone.
    fn fold_guidance_told(&mut self, e: &MessageHandedOver) {
        for held in &e.told {
            self.by_hooks.insert(held.name.clone(), held.id.clone());
            self.taken.remove(&held.name);
        }
        if !e.parts.name.is_empty() {
            self.parts = Some(e.parts.clone());
        } else if self
            .parts
            .as_ref()
            .is_some_and(|p| e.told.iter().any(|t| t.name == p.name))
        {
            self.parts = None;
        }
        self.gone.retain(|g| !e.servers_told.contains(g));
        self.calls.insert(e.call.clone());
    }

    /// The one on its way is had by the agent. A message is *given*; if the conversation held it already it is *known*, and if it had
    /// answered it too, it is off.
    fn fold_given(&mut self, e: &MessageGiven) {
        let Some(w) = self.on_way.take() else { return };
        self.looks.remove(&w.item.id);
        if e.held && e.answered {
            // Held and answered: off at once, and the worker is told.
        } else if e.held {
            self.known.push(w.item.id);
        } else {
            self.given.push(Given {
                steer: w.item.urgency == Urgency::Steer,
                id: w.item.id,
            });
        }
    }

    /// Refused, or it cannot be told: it waits again; a message that cannot be told waits with "look first".
    fn fold_not_taken(&mut self, e: &MessageNotTaken) {
        if self.on_way.as_ref().is_some_and(|w| w.item.id == e.id) {
            let back = self.on_way.take();
            self.waiting.extend(back);
        }
        self.refused.insert(e.id.clone());
        if e.why == NotTaken::CannotBeTold {
            self.looks.insert(e.id.clone());
        }
    }

    /// Takes `id` into the turn `at`, wherever it stood: waiting, on its way, given, known; or nowhere yet, then the run remembers it.
    fn name(&mut self, id: &str, at: usize) {
        self.seen.insert(id.to_owned());
        if let Some(at) = self.waiting.iter().position(|w| w.item.id == id) {
            self.waiting.remove(at);
        }
        if self.on_way.as_ref().is_some_and(|w| w.item.id == id) {
            self.on_way = None;
        }
        self.given.retain(|g| g.id != id);
        self.passed_over.remove(id);
        self.known.retain(|k| k != id);
        self.looks.remove(id);
        if let Some(turn) = self.running.get_mut(at) {
            if !turn.took.iter().any(|t| t == id) {
                turn.took.push(id.to_owned());
            }
        }
    }

    fn fold_turn_started(&mut self, e: &TurnStarted) {
        self.agent_ready = true;
        if !e.typed.is_empty() || !e.beginning.is_empty() {
            self.typed_seen = true;
        }
        // A prompt that is not running begins a turn, or is noted beside the one that runs; a word without a prompt, or of one that runs,
        // joins the last.
        let at = match self.running.iter().position(|r| r.prompt == e.prompt) {
            Some(at) => at,
            None if e.prompt.is_empty() && !self.running.is_empty() => self.running.len() - 1,
            None => {
                if self.running.is_empty() {
                    self.turn = e.turn;
                }
                self.running.push(Running {
                    prompt: e.prompt.clone(),
                    took: Vec::new(),
                });
                self.running.len() - 1
            }
        };
        // At a terminal a steer that is given, and a turn begins without naming it, is passed over: with the end of the next completed turn
        // it is off.
        if self.terminal {
            for g in &self.given {
                if g.steer && !e.took.contains(&g.id) {
                    self.passed_over.insert(g.id.clone());
                }
            }
        }
        for id in &e.took {
            self.name(id, at);
        }
    }

    /// The turns that end for a word about `prompt`: that one and what began before it, or all if the word names none. None, if no turn
    /// of that prompt runs.
    fn ended_by(&self, prompt: &str) -> Option<usize> {
        if self.running.is_empty() {
            return None;
        }
        if prompt.is_empty() {
            return Some(self.running.len());
        }
        self.running
            .iter()
            .position(|r| r.prompt == prompt)
            .map(|at| at + 1)
    }

    fn fold_turn_ended(&mut self, e: &TurnEnded) {
        let Some(count) = self.ended_by(&e.prompt) else {
            return;
        };
        let had: Vec<String> = self.running.drain(..count).flat_map(|r| r.took).collect();
        for id in &e.settles {
            self.seen.insert(id.clone());
            self.waiting.retain(|w| &w.item.id != id);
            if self.on_way.as_ref().is_some_and(|w| &w.item.id == id) {
                self.on_way = None;
            }
        }
        self.given.retain(|g| !e.settles.contains(&g.id));
        self.passed_over.retain(|id| !e.settles.contains(id));
        self.known.retain(|id| !e.settles.contains(id));
        let rest: Vec<String> = had
            .into_iter()
            .filter(|id| !e.settles.contains(id))
            .collect();
        match e.how {
            // What the turn had taken and nothing named: the program has it still, and will take it up by itself.
            TurnHow::Completed | TurnHow::Interrupted => {
                for id in rest {
                    self.given.push(Given { id, steer: false });
                }
            }
            // Cut on purpose it is off; else the conversation holds it, and no turn has answered it. The same for a turn that failed.
            TurnHow::Cut if e.on_purpose => {}
            TurnHow::Cut | TurnHow::Limit | TurnHow::Failed => self.known.extend(rest),
        }
        // What the agent refused is offered again after a turn's end.
        self.refused.clear();
        self.cut_asked = false;
        self.limit_held = e.how == TurnHow::Limit;
        match e.how {
            TurnHow::Completed => {
                self.turn_completed = true;
                self.turn_cut = false;
            }
            TurnHow::Interrupted => self.turn_cut = false,
            // A turn that was cut on purpose is no cut turn for the session: whoever stopped it had a reason.
            TurnHow::Cut | TurnHow::Limit | TurnHow::Failed => self.turn_cut = !e.on_purpose,
        }
    }

    /// A compaction took what hooks gave: what the agent has is the system prompt with its old text, so the replacements and the removals
    /// are due again, and those alone are given again in the middle of a turn. The parts of a long text begin anew.
    fn fold_shortened(&mut self, _: &ConversationShortened) {
        self.taken
            .extend(std::mem::take(&mut self.by_hooks).into_keys());
        self.parts = None;
    }

    fn fold_begun(&mut self, e: &RunBegun) {
        self.begun = true;
        // A run that took over is prepared already: no RunPrepared comes to carry the launch on.
        self.launch = (e.took_over == TookOver::default()).then(|| e.launch.clone());
        self.name = e.launch.run.clone();
        self.worker = e.launch.opening.name.replace('.', "_");
        self.directory.clone_from(&e.launch.opening.directory);
        self.ways = e.launch.ways.clone();
        self.model = e.launch.model.clone();
        self.effort = e.launch.effort.clone();
        self.terminal = e.launch.opening.kind == Kind::Own;
        self.one_off = e.launch.opening.kind == Kind::OneOff || !e.launch.request.is_empty();
        // The launch of a run that goes on after a typed clear names the new conversation already: the order of the look is the old one
        // first and the present one last, and that is below.
        if e.took_over == TookOver::default() {
            self.in_conversation(&e.launch.conversation);
        }
        self.fresh_conversation = e.launch.conversation.is_empty() && !e.launch.titled;
        if !e.launch.request.is_empty() {
            // The request of a one-off session is what its run waits with; nobody can write to that session.
            self.accept(&Item {
                id: if e.launch.opening.name.is_empty() {
                    REQUEST.to_owned()
                } else {
                    e.launch.opening.name.clone()
                },
                text: e.launch.request.clone(),
                urgency: Urgency::Wake,
                guidance: false,
                from: PERSON.to_owned(),
                accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                passed_before: false,
            });
        }
        // What the agent has from the start is what the launch carries, one piece for each block. After a typed clear it is what the running
        // process was started with, and nothing was given by hooks yet.
        self.from_start = e
            .launch
            .guidance
            .iter()
            .map(|piece| (piece.name.clone(), piece.id.clone()))
            .collect();
        if e.took_over != TookOver::default() {
            self.prepared = true;
            self.agent_ready = true;
            self.fresh_conversation = true;
            self.in_conversation(&e.took_over.old_conversation);
            self.in_conversation(&e.took_over.conversation);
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
        self.begin.insert(item.id.clone(), beginning(&item.text));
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
            && !self.limit_held
    }

    /// What may be offered now, apart from whether a turn runs: not what was refused.
    fn offered(&self) -> impl Iterator<Item = &Waiting> {
        self.waiting
            .iter()
            .filter(|w| !self.refused.contains(&w.item.id))
    }

    /// What goes next: the more urgent, then the oldest. While a turn runs only what joins it goes: a steer, and an
    /// urgent message, which is one write. A wake waits for the turn's end; an interrupt asks for the cut.
    fn pick(&self) -> Option<Item> {
        if !self.can_give() {
            return None;
        }
        self.offered()
            .filter(|w| {
                !self.turn_runs()
                    || matches!(
                        self.lowered(w.item.urgency),
                        Urgency::Steer | Urgency::Urgent
                    )
            })
            .min_by_key(|w| {
                (
                    std::cmp::Reverse(rank(w.item.urgency)),
                    w.item.accepted,
                    w.seq,
                )
            })
            .map(|w| w.item.clone())
    }

    /// Whether an interrupt waits for a turn that runs and the cut is not asked for yet.
    fn interrupt_waits(&self) -> bool {
        self.can_give_in_principle()
            && self.turn_runs()
            && !self.cut_asked
            && self
                .offered()
                .any(|w| self.lowered(w.item.urgency) == Urgency::Interrupt)
    }

    /// Like `can_give`, but not held by a message on its way: the cut is asked for as soon as the interrupt waits.
    fn can_give_in_principle(&self) -> bool {
        self.begun && self.agent_ready && !self.over && !self.stopping && self.ending.is_none()
    }

    /// Whether the agent will go on with something that it has: a message given, or on its way, that no turn has answered yet.
    fn program_goes_on(&self) -> bool {
        !self.terminal && (!self.given.is_empty() || self.on_way.is_some())
    }

    /// Whether something is left: a message that the run was passed and that is neither answered nor cut on purpose.
    fn owes(&self) -> bool {
        !self.waiting.is_empty()
            || self.on_way.is_some()
            || !self.given.is_empty()
            || !self.known.is_empty()
            || self.running.iter().any(|r| !r.took.is_empty())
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
            // The program's own exit, or a start that was overtaken, after a stop or an end that was asked: it is that end.
            (Ending::Exited | Ending::CouldNotStart, Some(asked)) => asked.why,
            (Ending::Exited | Ending::Killed | Ending::CouldNotStart, None) if self.stopping => {
                Ending::Stopped
            }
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
            left: self.owes(),
            reason: String::new(),
            turn_completed: self.turn_completed,
            // The turn that a stop or an interrupt cut is no cut turn for the session: whoever asked had a reason. One that is still
            // running is recorded as cut first, so it is counted here.
            turn_cut: self.turn_cut,
        }
    }

    // ---- what the run answers to the outside

    /// How an ask ended, for the door that reports it; none if there is no such ask or it is open.
    pub fn ask_ended(&self, call: &str) -> Option<AskEnded> {
        self.asks.get(call).and_then(|a| a.ended.clone())
    }

    /// Whether the run is over.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The ids handed over and not answered: on their way, given, taken by a turn that runs, known.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unanswered(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.on_way.iter().map(|w| w.item.id.clone()).collect();
        ids.extend(self.given.iter().map(|g| g.id.clone()));
        ids.extend(self.running.iter().flat_map(|r| r.took.clone()));
        ids.extend(self.known.iter().cloned());
        ids
    }

    /// Where a message is; none if it is answered, or the run does not have it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn where_is(&self, id: &str) -> Option<Where> {
        if self.waiting.iter().any(|w| w.item.id == id) {
            Some(Where::Waiting)
        } else if self.on_way.as_ref().is_some_and(|w| w.item.id == id) {
            Some(Where::OnItsWay)
        } else if self.given.iter().any(|g| g.id == id) {
            Some(Where::Given)
        } else if self.running.iter().any(|r| r.took.iter().any(|t| t == id)) {
            Some(Where::Taken)
        } else if self.known.iter().any(|k| k == id) {
            Some(Where::Known)
        } else {
            None
        }
    }

    /// Whether a turn runs, as the program has said.
    pub fn turn_is_running(&self) -> bool {
        self.turn_runs()
    }

    /// The ids that wait, in the order in which they would go.
    #[cfg(any(test, feature = "test-support"))]
    pub fn waiting(&self) -> Vec<String> {
        let mut at: Vec<&Waiting> = self.waiting.iter().collect();
        at.sort_by_key(|w| {
            (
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
        // A stop, a clear or a close that came before the run began ends it as soon as it has: the program is not started for it.
        let early = if self.stopping {
            Some(Ending::Stopped)
        } else {
            self.ending.as_ref().map(|e| e.why)
        };
        if let Some(how) = early {
            let ended = tx.state.run_ended("", how, 0, 0, "", Vec::new());
            tx.push(ended);
        }
        Ok(tx.done())
    }

    /// PostMessage.
    pub fn post(&self, cmd: &PostMessage) -> Result<Vec<RunEvent>, RunIsOver> {
        // From StopAsked or EndAsked on a run takes nothing more: the worker keeps the message for the next run.
        if self.over || self.stopping || self.ending.is_some() {
            return Err(RunIsOver {});
        }
        let mut tx = Tx::new(self);
        for item in &cmd.items {
            // Guidance is no message, and is not posted: the door asks for it. A message whose id the run knows, also because a turn has
            // named it, records nothing.
            if item.guidance {
                continue;
            }
            if tx.state.knows(&item.id) {
                // A turn that runs has named it by its uuid, before it came: it is noted under its real id, so that the turn's end settles
                // it. Else (a repeat) nothing is recorded.
                if tx.state.named_by_uuid_only(&item.id) {
                    tx.push(MessagePosted { item: item.clone() });
                }
                continue;
            }
            // Would it go at once? Ask a copy in which it waits.
            let mut probe = tx.state.clone();
            probe.accept(item);
            let goes_now = probe.pick().is_some_and(|p| p.id == item.id);
            if goes_now {
                tx.state.seen.insert(item.id.clone());
                tx.hand(item.clone());
            } else {
                tx.push(MessagePosted { item: item.clone() });
                // An interrupt that waits for the turn that runs asks for the cut.
                tx.cut_if_needed();
            }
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
        let waits = matches!(cmd.why, Ending::Cleared | Ending::Upgrade) && tx.state.turn_runs();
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
    pub fn send(&self, cmd: &SendMessage) -> Result<Vec<RunEvent>, SendMessageRefuses> {
        if self.over {
            return Err(RunIsOver {}.into());
        }
        if cmd.text.len() > MESSAGE_LIMIT {
            return Err(MessageTooLarge {
                size: cmd.text.len() as u64,
                limit: MESSAGE_LIMIT as u64,
            }
            .into());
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
        // A stop, or an end that was asked before the program started, ends the run here: the program is not started for it.
        let early = if self.stopping {
            Some(Ending::Stopped)
        } else {
            self.ending.as_ref().map(|e| e.why)
        };
        if let Some(how) = early {
            let ended = tx.state.run_ended("", how, 0, 0, "", Vec::new());
            tx.push(ended);
            return tx.done();
        }
        // Kept from RunBegun of a run that began here; a run that took over is prepared already and never comes to this.
        let Some(launch) = self.launch.clone() else {
            return Vec::new();
        };
        tx.push(RunPrepared {
            run: self.name.clone(),
            servers: fact.servers.clone(),
            launch,
            from_conversation: fact.from_conversation,
            from_start: fact.from_start.clone(),
            by_hooks: fact.by_hooks.clone(),
            gone: fact.gone.clone(),
        });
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
            empty: fact.empty,
        });
        tx.hand_over();
        tx.done()
    }

    /// RecordMessageGiven.
    pub fn message_given(&self, fact: &RecordMessageGiven) -> Vec<RunEvent> {
        if !self.live() || self.on_way.as_ref().is_none_or(|w| w.item.id != fact.id) {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        tx.push(MessageGiven {
            held: fact.held,
            answered: fact.answered,
            id: if fact.answered {
                fact.id.clone()
            } else {
                String::new()
            },
            run: if fact.answered {
                self.name.clone()
            } else {
                String::new()
            },
        });
        tx.hand_over();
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
        tx.hand_over();
        tx.begin_end_if_due();
        tx.done()
    }

    /// The names of the guidance blocks that the run has told or holds, also those that it was told no longer hold: a name once used never
    /// goes to another block.
    pub fn guidance_names(&self) -> BTreeSet<String> {
        self.from_start
            .keys()
            .chain(self.by_hooks.keys())
            .cloned()
            .collect()
    }

    /// The names of the blocks that the agent holds now, in order.
    pub fn guidance_held_names(&self) -> Vec<String> {
        self.guidance_names()
            .into_iter()
            .filter(|name| self.holds(name).is_some())
            .collect()
    }

    /// What the agent holds of the block `name`: the content id of its text, none if it holds none.
    fn holds(&self, name: &str) -> Option<&str> {
        match self.by_hooks.get(name) {
            Some(id) if id.is_empty() => None,
            Some(id) => Some(id),
            None => self.from_start.get(name).map(String::as_str),
        }
    }

    /// What is due to the agent from a hook's ask: the difference between the role as it is now and what the agent has. A block that the
    /// agent holds none of is new, one whose text is not the one it holds is changed (also one that is back at its first text, after a
    /// change), and one that the reading says is out, and that it holds, is removed. In the middle of a turn only what a compaction took.
    fn guidance_due(&self, ask: &RecordGuidanceAsked) -> Vec<Due> {
        let mut due = Vec::new();
        if !ask.mid_turn {
            due.extend(self.gone.iter().cloned().map(Due::ServerGone));
        }
        let wanted = |name: &str| !ask.mid_turn || self.taken.contains(name);
        for name in &ask.out {
            if self.holds(name).is_some() && wanted(name) {
                due.push(Due::Removed(name.clone()));
            }
        }
        for block in &ask.blocks {
            if !wanted(&block.name) {
                continue;
            }
            let now = Now {
                name: block.name.clone(),
                id: block.id.clone(),
                text: block.text.clone(),
            };
            match self.holds(&block.name) {
                None => due.push(Due::New(now)),
                Some(id) if id != block.id => due.push(Due::Changed(now)),
                Some(_) => {}
            }
        }
        due
    }

    /// RecordGuidanceAsked: a prompt's hook, or one after a tool's call, asks what guidance is due. A repeat of a call that was given
    /// something records nothing, and a hook that finds nothing due records nothing. Guidance is no message: it is not on its way, holds
    /// nothing up, is in no turn and answers nothing.
    pub fn guidance_asked(&self, ask: &RecordGuidanceAsked) -> Vec<RunEvent> {
        if !self.live() || ask.call.is_empty() || self.calls.contains(&ask.call) {
            return Vec::new();
        }
        let room = match usize::try_from(ask.room) {
            Ok(0) | Err(_) => words::ROOM,
            Ok(room) => room.saturating_sub(ROOM_KEPT).min(words::ROOM),
        };
        let begun = self.parts.as_ref().map(|p| words::Partial {
            name: p.name.clone(),
            id: p.id.clone(),
            given: p.given,
            of: p.of,
        });
        let composed = words::compose(&self.guidance_due(ask), begun.as_ref(), room);
        if composed.text.is_empty() {
            return Vec::new();
        }
        vec![MessageHandedOver {
            item: Item {
                id: format!("guidance/{}", ask.call),
                text: composed.text,
                urgency: Urgency::Wake,
                guidance: true,
                from: String::new(),
                accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                passed_before: false,
            },
            way: Urgency::Wake,
            call: ask.call.clone(),
            look: Vec::new(),
            directory: String::new(),
            told: composed
                .told
                .into_iter()
                .map(|t| Held {
                    name: t.name,
                    id: t.id,
                })
                .collect(),
            parts: composed
                .partial
                .map(|p| Parts {
                    name: p.name,
                    id: p.id,
                    given: p.given,
                    of: p.of,
                })
                .unwrap_or_default(),
            servers_told: composed.servers,
        }
        .into()]
    }

    /// RecordTurnStarted.
    pub fn turn_started(&self, fact: &RecordTurnStarted) -> Vec<RunEvent> {
        if !self.live() {
            return Vec::new();
        }
        // What the program names is compared with what the run has: a child names a message by its uuid.
        let mut took: Vec<String> = fact.took.iter().map(|n| self.canon(n)).collect();
        if fact.joins {
            // The echo of a message: in a turn, of one that no turn has taken, it joined; outside a turn it is the bare echo of a repeat.
            if !self.turn_runs() {
                return Vec::new();
            }
            took.retain(|id| !self.running.iter().any(|r| r.took.contains(id)));
            if took.is_empty() {
                return Vec::new();
            }
        }
        // The first words: what the person typed, or else the beginning of the message that the turn took.
        let words = if fact.typed.is_empty() {
            took.iter()
                .find_map(|id| self.begin.get(id))
                .cloned()
                .unwrap_or_default()
        } else {
            fact.typed.clone()
        };
        let first_words = !words.is_empty()
            && self.title.is_empty()
            && !self.typed_seen
            && self.fresh_conversation;
        let turn = if self.turn_runs() {
            self.turn
        } else {
            self.turn + 1
        };
        let mut tx = Tx::new(self);
        tx.push(TurnStarted {
            run: self.name.clone(),
            turn,
            took,
            typed: fact.typed.clone(),
            beginning: if first_words { words } else { String::new() },
            prompt: fact.prompt.clone(),
        });
        // An interrupt that was posted before this turn began waited behind the message on its way: the cut is asked for now, in the
        // same step (it was handed over before the turn began, so it is written as `now`, which cuts by itself).
        tx.cut_if_needed();
        // The turn took the message that was on its way, and what waited behind it may join this turn: it goes now, in the same step.
        tx.hand_over();
        tx.done()
    }

    /// RecordTurnEnded. The words of the program are what ends a turn, and nothing else: one for a prompt that does not run, or when no
    /// turn runs, changes nothing.
    pub fn turn_ended(&self, fact: &RecordTurnEnded) -> Vec<RunEvent> {
        if !self.live() {
            return Vec::new();
        }
        let Some(ended) = self.ended_by(&fact.prompt) else {
            return Vec::new();
        };
        let mut tx = Tx::new(self);
        // A turn that was asked to be cut (or the run to stop) and ended in an execution error was cut; else it failed.
        let how = if fact.during_execution
            && fact.how == TurnHow::Failed
            && (self.cut_asked || self.stopping)
        {
            TurnHow::Cut
        } else {
            fact.how
        };
        let names: Vec<String> = fact.names.iter().map(|n| self.canon(n)).collect();
        tx.push(self.turn_end(how, &fact.text, &names, &fact.prompt, ended));
        tx.close_asks();
        if !tx.state.turn_runs() {
            // A one-off request has the one turn: its end is the request's. A limit ends it by itself, with its own time, and a cut is
            // the end of the run, which is on its way.
            let closes = self.one_off
                && !matches!(how, TurnHow::Limit | TurnHow::Cut)
                && !self.stopping
                && self.ending.is_none();
            // A one-off request's program does not wait out a usage limit: its turn ended at it, and the run ends with it, with the time
            // that was named, if any.
            let ends_at_limit =
                self.one_off && how == TurnHow::Limit && !self.stopping && self.ending.is_none();
            if closes {
                tx.push(EndAsked {
                    why: Ending::Closed,
                    until: angzarr_embedded::Timestamp::UNIX_EPOCH,
                });
            } else if ends_at_limit {
                tx.push(EndAsked {
                    why: Ending::Limit,
                    until: self
                        .limit_until
                        .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH),
                });
            }
            tx.begin_end_if_due();
            // After a turn's end the next message goes, also after a failed one; not after a limit (the fold holds it), and not after a
            // cut that nobody asked for, which is the death of the program: its exit ends the run.
            if how != TurnHow::Cut || self.cut_asked {
                tx.hand_over();
            }
        }
        tx.done()
    }

    /// The end of `ended` of the turns that run, by what the program said: what is answered, what a turn that did not answer had taken, and
    /// whether it was cut on purpose, which a usage limit never is. `goes_on`: whether the program has more to do by itself.
    fn turn_end(
        &self,
        how: TurnHow,
        text: &str,
        names: &[String],
        prompt: &str,
        ended: usize,
    ) -> TurnEnded {
        let had: Vec<String> = self
            .running
            .iter()
            .take(ended)
            .flat_map(|r| r.took.clone())
            .collect();
        let mut settles: Vec<String> = Vec::new();
        let mut settle = |ids: &mut dyn Iterator<Item = String>| {
            for id in ids {
                if !settles.contains(&id) {
                    settles.push(id);
                }
            }
        };
        if matches!(how, TurnHow::Completed | TurnHow::Interrupted) {
            settle(&mut names.iter().cloned());
            if self.terminal {
                // What the turn had taken is answered by it.
                settle(&mut had.iter().cloned());
            }
        }
        if how == TurnHow::Completed {
            // The conversation held it, and the next completed turn takes it off; so does a steer that no turn at a terminal ever named.
            settle(&mut self.known.iter().cloned());
            settle(&mut self.passed_over.iter().cloned());
        }
        let cut = !matches!(how, TurnHow::Completed | TurnHow::Interrupted);
        let mut event = TurnEnded {
            run: self.name.clone(),
            turn: self.turn,
            how,
            settles,
            text: text.to_owned(),
            goes_on: false,
            took: if cut { had } else { Vec::new() },
            on_purpose: how == TurnHow::Cut && (self.stopping || self.cut_asked),
            prompt: prompt.to_owned(),
        };
        let mut after = self.clone();
        after.fold(&RunEvent::TurnEnded(event.clone()));
        event.goes_on = after.program_goes_on();
        event
    }

    /// RecordConversationShortened: a compaction is done, and took what hooks gave. Nothing happens where hooks gave nothing.
    pub fn conversation_shortened(&self, _: &RecordConversationShortened) -> Vec<RunEvent> {
        if !self.live() || (self.by_hooks.is_empty() && self.parts.is_none()) {
            return Vec::new();
        }
        vec![ConversationShortened {}.into()]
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

    /// RecordAskAnswered, recorded at `at`. An answer that lands after the time of the ask is too late and records nothing: the agent was
    /// told by then that nobody answered, also when the store was away and the decline is not on record yet.
    pub fn ask_answered(
        &self,
        fact: &RecordAskAnswered,
        at: angzarr_embedded::Timestamp,
    ) -> Vec<RunEvent> {
        let in_time = self.asks.get(&fact.call).is_some_and(|ask| at <= ask.until);
        if !self.open(&fact.call) || !in_time {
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
        // A clear that is told twice (the program's hook tried again with the same call): the run that went on is in that conversation
        // already, and clears nothing more.
        if fact.how == Ending::Cleared
            && !fact.conversation.is_empty()
            && self.conversations.last() == Some(&fact.conversation)
        {
            return Vec::new();
        }
        let mut tx = Tx::new(self);
        // A turn that the agent was in is cut by its exit: it is recorded first, as cut, and then the end of the run; never the end alone.
        if self.turn_runs() {
            tx.push(self.turn_end(TurnHow::Cut, "", &[], "", self.running.len()));
        }
        tx.close_asks();
        let ended = tx.state.run_ended(
            &fact.run,
            fact.how,
            fact.code,
            fact.signal,
            &fact.goes_on_as,
            fact.differs.clone(),
        );
        let mut ended = ended;
        ended.reason.clone_from(&fact.reason);
        tx.push(ended);
        tx.done()
    }
}

impl Run for DefaultRun {
    fn begin_run(
        &self,
        cmd: &BeginRun,
        _: &Context,
    ) -> Result<BeginRunEmits<Self>, Failed<BeginRunRefuses>> {
        self.begin(cmd).map_err(Failed::from).and_then(|events| {
            emits!(RunEvent, BeginRunEmits, RunBegun, RunEnded)(events).map_err(Failed::from)
        })
    }
    fn post_message(
        &self,
        cmd: &PostMessage,
        _: &Context,
    ) -> Result<PostMessageEmits<Self>, Failed<RunIsOver>> {
        self.post(cmd).map_err(Failed::from).and_then(|events| {
            emits!(
                RunEvent,
                PostMessageEmits,
                MessagePosted,
                MessageHandedOver,
                CutAsked
            )(events)
            .map_err(Failed::from)
        })
    }
    fn stop_run(
        &self,
        cmd: &StopRun,
        _: &Context,
    ) -> Result<StopRunEmits<Self>, Failed<RunIsOver>> {
        self.stop(cmd).map_err(Failed::from).and_then(|events| {
            emits!(RunEvent, StopRunEmits, StopAsked)(events).map_err(Failed::from)
        })
    }
    fn end_run(&self, cmd: &EndRun, _: &Context) -> Result<EndRunEmits<Self>, Failed<RunIsOver>> {
        self.end(cmd).map_err(Failed::from).and_then(|events| {
            emits!(RunEvent, EndRunEmits, EndAsked, AskEnded, EndBegun)(events)
                .map_err(Failed::from)
        })
    }
    fn ask_permission(
        &self,
        cmd: &AskPermission,
        _: &Context,
    ) -> Result<AskPermissionEmits<Self>, Failed<RunIsOver>> {
        self.ask(cmd).map_err(Failed::from).and_then(|events| {
            emits!(RunEvent, AskPermissionEmits, AskRaised)(events).map_err(Failed::from)
        })
    }
    fn send_message(
        &self,
        cmd: &SendMessage,
        _: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<SendMessageRefuses>> {
        self.send(cmd).map_err(Failed::from).and_then(|events| {
            emits!(RunEvent, SendMessageEmits, MessageSent)(events).map_err(Failed::from)
        })
    }
    fn record_prepared(&self, f: &RecordPrepared, _: &Context) -> Result<RecordPreparedEmits, Bug> {
        emits!(RunEvent, RecordPreparedEmits, RunPrepared, RunEnded)(self.prepared(f))
    }
    fn record_agent_started(
        &self,
        f: &RecordAgentStarted,
        _: &Context,
    ) -> Result<RecordAgentStartedEmits, Bug> {
        emits!(
            RunEvent,
            RecordAgentStartedEmits,
            AgentStarted,
            MessageHandedOver
        )(self.agent_started(f))
    }
    fn record_message_given(
        &self,
        f: &RecordMessageGiven,
        _: &Context,
    ) -> Result<RecordMessageGivenEmits, Bug> {
        emits!(
            RunEvent,
            RecordMessageGivenEmits,
            MessageGiven,
            MessageHandedOver
        )(self.message_given(f))
    }
    fn record_message_not_taken(
        &self,
        f: &RecordMessageNotTaken,
        _: &Context,
    ) -> Result<RecordMessageNotTakenEmits, Bug> {
        emits!(
            RunEvent,
            RecordMessageNotTakenEmits,
            MessageNotTaken,
            MessageHandedOver,
            EndBegun
        )(self.message_not_taken(f))
    }
    fn record_guidance_asked(
        &self,
        f: &RecordGuidanceAsked,
        _: &Context,
    ) -> Result<RecordGuidanceAskedEmits, Bug> {
        emits!(RunEvent, RecordGuidanceAskedEmits, MessageHandedOver)(self.guidance_asked(f))
    }
    fn record_turn_started(
        &self,
        f: &RecordTurnStarted,
        _: &Context,
    ) -> Result<RecordTurnStartedEmits, Bug> {
        emits!(
            RunEvent,
            RecordTurnStartedEmits,
            TurnStarted,
            CutAsked,
            MessageHandedOver
        )(self.turn_started(f))
    }
    fn record_turn_ended(
        &self,
        f: &RecordTurnEnded,
        _: &Context,
    ) -> Result<RecordTurnEndedEmits, Bug> {
        emits!(
            RunEvent,
            RecordTurnEndedEmits,
            TurnEnded,
            AskEnded,
            EndAsked,
            EndBegun,
            MessageHandedOver
        )(self.turn_ended(f))
    }
    fn record_conversation_shortened(
        &self,
        f: &RecordConversationShortened,
        _: &Context,
    ) -> Result<RecordConversationShortenedEmits, Bug> {
        emits!(
            RunEvent,
            RecordConversationShortenedEmits,
            ConversationShortened
        )(self.conversation_shortened(f))
    }
    fn record_title(&self, f: &RecordTitle, _: &Context) -> Result<RecordTitleEmits, Bug> {
        emits!(RunEvent, RecordTitleEmits, TitleMade)(self.title(f))
    }
    fn record_model_chosen(
        &self,
        f: &RecordModelChosen,
        _: &Context,
    ) -> Result<RecordModelChosenEmits, Bug> {
        emits!(RunEvent, RecordModelChosenEmits, ModelChosen)(self.model_chosen(f))
    }
    fn record_limit_reached(
        &self,
        f: &RecordLimitReached,
        _: &Context,
    ) -> Result<RecordLimitReachedEmits, Bug> {
        emits!(RunEvent, RecordLimitReachedEmits, LimitReached)(self.limit_reached(f))
    }
    fn record_ask_answered(
        &self,
        f: &RecordAskAnswered,
        ctx: &Context,
    ) -> Result<RecordAskAnsweredEmits, Bug> {
        emits!(RunEvent, RecordAskAnsweredEmits, AskEnded)(self.ask_answered(f, ctx.recorded_at()))
    }
    fn record_ask_overdue(
        &self,
        f: &RecordAskOverdue,
        _: &Context,
    ) -> Result<RecordAskOverdueEmits, Bug> {
        emits!(RunEvent, RecordAskOverdueEmits, AskEnded)(self.ask_overdue(f))
    }
    fn record_run_ended(
        &self,
        f: &RecordRunEnded,
        _: &Context,
    ) -> Result<RecordRunEndedEmits, Bug> {
        emits!(RunEvent, RecordRunEndedEmits, TurnEnded, AskEnded, RunEnded)(self.run_over(f))
    }

    apply_by_fold!(
        apply_run_begun(RunBegun),
        apply_run_ended(RunEnded),
        apply_message_posted(MessagePosted),
        apply_message_handed_over(MessageHandedOver),
        apply_message_not_taken(MessageNotTaken),
        apply_cut_asked(CutAsked),
        apply_stop_asked(StopAsked),
        apply_end_asked(EndAsked),
        apply_ask_ended(AskEnded),
        apply_end_begun(EndBegun),
        apply_ask_raised(AskRaised),
        apply_message_sent(MessageSent),
        apply_run_prepared(RunPrepared),
        apply_agent_started(AgentStarted),
        apply_message_given(MessageGiven),
        apply_turn_started(TurnStarted),
        apply_turn_ended(TurnEnded),
        apply_conversation_shortened(ConversationShortened),
        apply_title_made(TitleMade),
        apply_model_chosen(ModelChosen),
        apply_limit_reached(LimitReached),
    );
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
