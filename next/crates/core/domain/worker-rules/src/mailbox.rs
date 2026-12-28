use std::cmp::Reverse;

use crate::{lowered, MessageId, Way};

/// Whether an id was seen before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepted {
    New,
    Known,
}

/// Whether the agent is in a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    None,
    Running,
}

/// The message to hand over next, and the way to do it with the ways the agent has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: MessageId,
    pub way: Way,
    /// Given before and not answered: the agent is told so.
    pub retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Not with the agent. `held`: refused, and not offered again before a turn ends.
    Waiting { held: bool },
    /// With the agent, in the turn that has not ended.
    /// `released`: how many times a release had happened when it was given.
    Given { order: u64, released: u64 },
    /// Answered, or left behind by a turn cut on purpose: never given again.
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: MessageId,
    way: Way,
    retry: bool,
    /// The order of acceptance: the age.
    age: u64,
    state: State,
}

impl Entry {
    /// What puts one waiting message before another: the more urgent, then the older. A clear that was sent before a message
    /// would go first in this key (a count of clears before the message, smaller first), so that nothing passes it; the MVP has none.
    fn order(&self) -> (Reverse<Way>, u64) {
        (Reverse(self.way), self.age)
    }
}

/// The messages of one worker, and where each is: waiting, given in the turn that runs, or finished. It remembers every id it
/// has accepted, so that a send repeated under its id is known. A holder of the worker's state keeps one and calls one method
/// from each `apply_*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mailbox {
    entries: Vec<Entry>,
    given: u64,
    /// How many times what was refused was let go to be offered again.
    released: u64,
}

impl Mailbox {
    fn find(&mut self, id: &MessageId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == *id)
    }

    /// Takes a message in. An id seen before, in whatever state, is `Known` and changes nothing; the same words under another
    /// id are another message. `retry` marks one that is given again after a crash.
    pub fn accept(&mut self, id: MessageId, way: Way, retry: bool) -> Accepted {
        if self.find(&id).is_some() {
            return Accepted::Known;
        }
        let age = self.entries.len() as u64;
        self.entries.push(Entry {
            id,
            way,
            retry,
            age,
            state: State::Waiting { held: false },
        });
        Accepted::New
    }

    /// Which message goes next, if any may now: the head of the order among those that wait and are not held, in the way
    /// that the agent has (`lowered`). `None`: it has to wait, since a wake does not join a running turn.
    pub fn next(&self, turn: Turn, ways: &[Way]) -> Option<Offer> {
        let head = self
            .entries
            .iter()
            .filter(|e| e.state == State::Waiting { held: false })
            .min_by_key(|e| e.order())?;
        let way = lowered(head.way, ways);
        if turn == Turn::Running && way == Way::Wake {
            return None;
        }
        Some(Offer {
            id: head.id.clone(),
            way,
            retry: head.retry,
        })
    }

    /// The agent has it. Only a message that waits and is not held can be given, so nothing is given twice in one run;
    /// `false` otherwise. When an interrupt cut the turn, call `turn_cut` before giving the interrupt.
    pub fn given(&mut self, id: &MessageId) -> bool {
        let (order, released) = (self.given, self.released);
        match self.find(id) {
            Some(e) if e.state == (State::Waiting { held: false }) => {
                e.state = State::Given { order, released };
                self.given += 1;
                true
            }
            _ => false,
        }
    }

    /// A turn ended with these answered. Anything refused is offered again from now on.
    pub fn answered(&mut self, ids: &[MessageId]) {
        for e in &mut self.entries {
            if matches!(e.state, State::Given { .. }) && ids.contains(&e.id) {
                e.state = State::Done;
            }
        }
        self.release();
    }

    /// The agent did not take it: it waits until a turn ends, and is offered again then.
    ///
    /// A refusal that is told after the offer was let go already (a turn started or ended since the message was given: the
    /// refusal came late) is not held: nothing is left to let it go, and it would wait for ever at an idle agent.
    pub fn refused(&mut self, id: &MessageId) {
        let released = self.released;
        if let Some(e) = self.find(id) {
            if let State::Given { released: at, .. } = e.state {
                e.state = State::Waiting {
                    held: at == released,
                };
            }
        }
    }

    /// The turn was cut on purpose (a stop, an interrupt, a closed terminal): what it was given is in the conversation and
    /// is not given again. What only waited still waits.
    pub fn turn_cut(&mut self) {
        for e in &mut self.entries {
            if matches!(e.state, State::Given { .. }) {
                e.state = State::Done;
            }
        }
        self.release();
    }

    /// A turn was cut on purpose and told so: what it was given is in the conversation, and is done. What was given after it began
    /// (an interrupt) is not, and stays given. An empty list is a cut that named nothing (older records): all that was given.
    pub fn turn_cut_of(&mut self, ids: &[MessageId]) {
        if ids.is_empty() {
            return self.turn_cut();
        }
        for e in &mut self.entries {
            if matches!(e.state, State::Given { .. }) && ids.contains(&e.id) {
                e.state = State::Done;
            }
        }
        self.release();
    }

    /// The run was lost in a turn: what was given and not answered waits again, in the order it was given, marked as a retry.
    /// A new agent has no turn to join, so each is a wake [inferred]; its age is kept, so it goes before what came later.
    /// Returns what it gave back.
    pub fn crashed(&mut self) -> Vec<MessageId> {
        let back = self.unanswered();
        for e in &mut self.entries {
            if matches!(e.state, State::Given { .. }) {
                e.state = State::Waiting { held: false };
                e.way = Way::Wake;
                e.retry = true;
            }
        }
        self.release();
        back
    }

    /// These were handed over and no turn took them (the run was ended on purpose first): they wait again, marked as a retry, in the order
    /// they were given. Returns what it gave back.
    pub fn give_back(&mut self, ids: &[MessageId]) -> Vec<MessageId> {
        let mut back: Vec<(u64, MessageId)> = Vec::new();
        for e in &mut self.entries {
            if let State::Given { order, .. } = e.state {
                if ids.contains(&e.id) {
                    back.push((order, e.id.clone()));
                    e.state = State::Waiting { held: false };
                    e.way = Way::Wake;
                    e.retry = true;
                }
            }
        }
        self.release();
        back.sort();
        back.into_iter().map(|(_, id)| id).collect()
    }

    /// What was given and has no answer yet, in the order given: what a crash gives again.
    pub fn unanswered(&self) -> Vec<MessageId> {
        let mut given: Vec<(u64, &MessageId)> = self
            .entries
            .iter()
            .filter_map(|e| match e.state {
                State::Given { order, .. } => Some((order, &e.id)),
                _ => None,
            })
            .collect();
        given.sort();
        given.into_iter().map(|(_, id)| id.clone()).collect()
    }

    /// What waits, held ones too, in the order it would go.
    pub fn waiting(&self) -> Vec<MessageId> {
        let mut waiting: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| matches!(e.state, State::Waiting { .. }))
            .collect();
        waiting.sort_by_key(|e| e.order());
        waiting.into_iter().map(|e| e.id.clone()).collect()
    }

    fn release(&mut self) {
        self.released += 1;
        for e in &mut self.entries {
            if e.state == (State::Waiting { held: true }) {
                e.state = State::Waiting { held: false };
            }
        }
    }
}

#[cfg(test)]
#[path = "mailbox.test.rs"]
mod tests;
