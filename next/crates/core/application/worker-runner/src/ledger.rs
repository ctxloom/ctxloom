//! What the body knows of the messages it handed over and of the agent's turns, in a form in which the order of two threads
//! cannot matter.
//!
//! Two threads write this: the hand-over's (a message is begun, then written, or refused) and the watcher's (the agent says a
//! turn began, a turn ended). Each fact is kept where it cannot be undone by the other thread's late bookkeeping:
//!
//! - A message goes only forward: `Giving` (a call is writing it) to `Written` (the program has it) to `Done` (a turn of the
//!   program's said it answered it). The hand-over's step from `Giving` to `Written` is made only if the message is still
//!   `Giving`: a turn that ended before the hand-over noted the write has already made it `Done`, and stays so.
//! - A message is noted before it is written, so that whatever the agent says of it finds it.
//! - Whether a turn runs is not a flag the hand-over sets: it is what the agent said (`turn`, written by the watcher alone, in
//!   the order the agent said it) and the messages that are given or written and not yet answered. An interrupt's message,
//!   written while a turn runs, keeps a wake out from the cut turn's end to the end of its own turn, with no counter.

use std::collections::BTreeMap;

use worker_ports::{MaybeGiven, MessageId, NotGiven};

/// How far one message has got.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Handed {
    /// The run decided to hand it over, and no call has begun: the turn that ends meanwhile goes on for it.
    Decided,
    /// A call is writing it now.
    Giving,
    /// The program has it, and no turn has answered it.
    Written,
    /// It may have reached the program (a write that failed, a message the program holds in a queue of its own).
    Maybe(String),
    /// A turn of the program's answered it.
    Done,
}

#[derive(Default)]
pub(crate) struct Ledger {
    handed: BTreeMap<String, Handed>,
    names: BTreeMap<String, MessageId>,
    /// The agent said a turn began and has not said it ended; the watcher alone writes it.
    turn: bool,
    /// The messages that the turn which runs has taken.
    taken: Vec<String>,
    /// The messages that the agent held when it was started, and the turn that it goes on with by itself answers: the
    /// program's names for them, in the order they were given. The first turn that ends and names no message is that turn's.
    continued: Vec<String>,
}

impl Ledger {
    /// What a message handed over before is answered, or none for a message that is new.
    pub(crate) fn answer(&self, uuid: &str) -> Option<Result<(), NotGiven>> {
        Some(match self.handed.get(uuid)? {
            Handed::Decided => return None,
            Handed::Written | Handed::Done => Ok(()),
            Handed::Maybe(why) => Err(NotGiven::MaybeGiven(MaybeGiven::new(why.clone()))),
            Handed::Giving => Err(NotGiven::MaybeGiven(MaybeGiven::new(
                "the same message is being handed over now",
            ))),
        })
    }

    /// Whether the agent said that a turn runs: what a terminal's hooks said, and nothing else.
    pub(crate) fn agent_turn(&self) -> bool {
        self.turn
    }

    /// Whether a turn runs or is about to: the agent's own, or a message that is being written or is written and not answered.
    pub(crate) fn turn_runs(&self) -> bool {
        self.turn
            || self
                .handed
                .values()
                .any(|h| matches!(h, Handed::Giving | Handed::Written))
    }

    /// Whether the turn that ends goes on: one runs or is about to, or a message is decided on and not yet begun.
    pub(crate) fn turn_goes_on(&self) -> bool {
        self.turn_runs() || self.handed.values().any(|h| matches!(h, Handed::Decided))
    }

    /// The agent holds the message already: it was given in a turn that was cut, and the agent goes on with that turn. It is
    /// as if it had been written, and no turn has answered it.
    pub(crate) fn took(&mut self, uuid: &str, message: &MessageId) {
        self.handed.insert(uuid.to_string(), Handed::Written);
        self.names.insert(uuid.to_string(), message.clone());
        self.continued.push(uuid.to_string());
    }

    /// A message is about to be written.
    pub(crate) fn begin(&mut self, uuid: &str, message: &MessageId) {
        self.handed.insert(uuid.to_string(), Handed::Giving);
        self.names.insert(uuid.to_string(), message.clone());
    }

    /// The program has the message, unless a turn already answered it.
    pub(crate) fn written(&mut self, uuid: &str) {
        self.settle(uuid, Handed::Written);
    }

    /// The message may have reached the program.
    pub(crate) fn maybe(&mut self, uuid: &str, why: String) {
        self.settle(uuid, Handed::Maybe(why));
    }

    fn settle(&mut self, uuid: &str, to: Handed) {
        if let Some(at) = self.handed.get_mut(uuid) {
            if *at == Handed::Giving {
                *at = to;
            }
        }
    }

    /// The run decided to hand the message over: it is noted before any call begins it, so that a turn that ends in between is known
    /// to go on for it. A message that is known already, in whatever state, stays as it is.
    pub(crate) fn decide(&mut self, uuid: &str, message: &MessageId) {
        self.handed
            .entry(uuid.to_string())
            .or_insert(Handed::Decided);
        self.names
            .entry(uuid.to_string())
            .or_insert_with(|| message.clone());
    }

    /// The message was certainly not written: it is as if it was never handed over.
    pub(crate) fn forget(&mut self, uuid: &str) {
        if matches!(
            self.handed.get(uuid),
            Some(Handed::Giving | Handed::Decided)
        ) {
            self.handed.remove(uuid);
            self.names.remove(uuid);
        }
    }

    /// The agent said a turn began.
    pub(crate) fn turn_began(&mut self) {
        self.turn = true;
    }

    /// The agent said a turn ended, answering `uuids`: the names of those that were handed over.
    pub(crate) fn turn_ended(&mut self, uuids: &[String]) -> Vec<MessageId> {
        self.turn = false;
        // The first turn that ends is the one that the agent went on with by itself, while there is such a turn: it answers what
        // it took up, whatever else it names (a steer joined it) or none.
        let mut uuids = uuids.to_vec();
        uuids.extend(std::mem::take(&mut self.continued));
        for uuid in &uuids {
            if let Some(at) = self.handed.get_mut(uuid) {
                *at = Handed::Done;
            }
        }
        self.names_of(&uuids)
    }

    /// A terminal's hook said a prompt was submitted, and which messages stand in it (by the ids of their tags): those that were handed over
    /// (or may have been) and no turn has answered are taken by the turn. A prompt that holds none, as one that the person typed,
    /// takes none, and an id that no message has is ignored. A message that no prompt names stays "not known to be answered".
    /// Whether this began the turn, and the names of the messages it took.
    pub(crate) fn prompted(&mut self, ids: &[MessageId]) -> (bool, Vec<MessageId>) {
        let first = !self.turn;
        self.turn = true;
        let mut names = Vec::new();
        for id in ids {
            let found = self.names.iter().find_map(|(uuid, name)| {
                let live = matches!(
                    self.handed.get(uuid),
                    Some(Handed::Giving | Handed::Written | Handed::Maybe(_))
                );
                (name == id && live && !self.taken.contains(uuid)).then(|| uuid.clone())
            });
            if let Some(uuid) = found {
                names.push(id.clone());
                self.taken.push(uuid);
            }
        }
        (first, names)
    }

    /// A terminal's hook said the turn is over: it answered every message it took.
    pub(crate) fn stopped(&mut self) -> Vec<MessageId> {
        let taken = std::mem::take(&mut self.taken);
        self.turn_ended(&taken)
    }

    /// The agent is over: no turn runs.
    pub(crate) fn exited(&mut self) {
        self.turn = false;
    }

    /// The names of the messages that were handed over under `uuids`.
    pub(crate) fn names_of(&self, uuids: &[String]) -> Vec<MessageId> {
        uuids
            .iter()
            .filter_map(|uuid| self.names.get(uuid).cloned())
            .collect()
    }
}

#[cfg(test)]
#[path = "ledger.test.rs"]
mod tests;
