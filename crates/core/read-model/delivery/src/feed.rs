//! The feed half of the delivery model: what a run's runner client is still owed after a
//! sequence it has handled: the turns queued and not yet fed
//! (`TurnQueued` without its `TurnFed`), a stop requested, and the run's end. Folded from the run
//! streams by [`crate::Deliveries`].
//!
//! The list is ordered by the sequence of the event that owes each item, and
//! the client's own `resume_after` bounds it: an `after` of 0 means the
//! client has handled none, so everything owed is listed; any other `after`
//! lists the items past it. A client's answer to an item is keyed by the
//! item's sequence, so a refold from the start of the run that lists an item
//! the client already answered is a duplicate answer, not a second act.
//!
//! The fold has no side effect: it records what each page says and acts on
//! nothing. RunEnded ends the list: a run that ended owes its client the end
//! alone, and nothing past it.

use std::collections::{BTreeMap, BTreeSet};

use angzarr_embedded::v1::Uuid;
use projection_ports::{Doc, Op, ProjectionError};
use runs::{EndCause, Face, Requester, RunEvent, TurnDelivery};

use crate::feed_stored as stored;

/// One thing a run's client is owed, and the sequence of the event that owes
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct Owed {
    pub sequence: u64,
    pub item: Owing,
    /// Refused by the engine and owed again once a turn ends or the engine
    /// starts one: kept at its position, so nothing queued after it
    /// overtakes it, and not told until then.
    pub held: bool,
    /// How many times the engine refused it (0: never).
    pub attempts: u32,
}

/// What is owed.
#[derive(Clone, Debug, PartialEq)]
pub enum Owing {
    /// A queued turn, not yet fed. Its kind (a wake, a steer, an urgent, an
    /// interrupt) is data for whoever feeds it: the feed hands it as that kind
    /// and the engine's own facts say what came of it.
    Turn(OwedTurn),
    /// A clear of the engine's conversation, not yet handed.
    Clear(OwedClear),
    /// A stop the run was asked for.
    Stop(OwedStop),
    /// The run's end.
    End(OwedEnd),
}

/// A turn as its `TurnQueued` recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct OwedTurn {
    pub resume: bool,
    pub message_ids: Vec<String>,
    pub delivery: TurnDelivery,
    /// The session the turn is addressed to.
    pub session: String,
    /// The turn re-sends messages whose earlier turn started and was lost: the engine is told
    /// so.
    pub retry: bool,
}

/// A clear as its `ClearQueued` recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct OwedClear {
    pub clear_id: String,
    /// The session whose conversation is cleared.
    pub session: String,
}

/// A stop as its `StopRequested` recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct OwedStop {
    pub reason: String,
    pub requester: Option<Requester>,
    pub cause: String,
}

/// A run's end as its `RunEnded` recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct OwedEnd {
    pub cause: EndCause,
}

/// One run's feed.
#[derive(Default)]
pub(crate) struct Run {
    /// The session the run is for, as its enqueue recorded it: the addressee of every turn and
    /// clear queued after (the queue is refused before the enqueue).
    pub(crate) session: String,
    /// How the run is faced, once its enqueue is seen; an enqueue that
    /// recorded none reads as driven.
    pub(crate) face: Option<Face>,
    /// Turns and stops owed, by the sequence that owes them.
    pub(crate) owed: BTreeMap<u64, Owing>,
    pub(crate) ended: Option<Owed>,
    /// The turns queued and not ended, oldest first, by the sequence of their
    /// `TurnQueued`: the first is the turn in flight.
    pub(crate) open: Vec<u64>,
    /// Each turn as it was owed, by the sequence that owed it, kept
    /// after it is fed so a refusal of part of it owes that part as it was, and so that
    /// an end naming all of its messages is known to end it.
    pub(crate) shapes: BTreeMap<u64, Owing>,
    /// The owed turns the engine refused, until a turn ends or the
    /// engine starts one.
    pub(crate) held: std::collections::BTreeSet<u64>,
    /// How many times the engine refused each owed turn.
    pub(crate) attempts: BTreeMap<u64, u32>,
}

/// The feeds of every run, by run stream root.
#[derive(Default)]
pub(crate) struct Feed {
    pub(crate) runs: BTreeMap<Vec<u8>, Run>,
    /// The runs folded since their rows were last committed.
    pub(crate) dirty: BTreeSet<Vec<u8>>,
}

impl Feed {
    /// Fold `event`, at `sequence` of the run stream rooted at `root`. Whether it changed what
    /// the run is owed (a row of the feed): an event no row shows is not a change.
    pub(crate) fn fold_run(&mut self, root: &[u8], sequence: u64, event: RunEvent) -> bool {
        let changed = self
            .runs
            .entry(root.to_vec())
            .or_default()
            .fold(sequence, event);
        self.dirty.insert(root.to_vec());
        changed
    }

    /// A tombstoned run stream: what the feed held of the run leaves, and what follows starts
    /// afresh.
    pub(crate) fn close_run(&mut self, root: &[u8]) {
        self.runs.remove(root);
        self.dirty.insert(root.to_vec());
    }

    pub(crate) fn row_changes(&self) -> Vec<Op> {
        self.dirty
            .iter()
            .flat_map(|root| stored::ops_for(root, self.runs.get(root)))
            .collect()
    }

    pub(crate) fn rows_saved(&mut self) {
        self.dirty.clear();
    }

    pub(crate) fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        self.runs = stored::restore(docs)?;
        Ok(())
    }

    /// What the run owes its client after `after`, the last sequence the
    /// client handled (0: none), oldest first. Empty for a run never seen.
    pub fn owed(&self, run: &Uuid, after: u64) -> Vec<Owed> {
        let Some(run) = self.runs.get(&run.value[..]) else {
            return Vec::new();
        };
        let past = |sequence: u64| after == 0 || sequence > after;
        if let Some(end) = &run.ended {
            return past(end.sequence)
                .then(|| end.clone())
                .into_iter()
                .collect();
        }
        run.owed
            .iter()
            .filter(|(sequence, _)| past(**sequence))
            .map(|(sequence, item)| Owed {
                sequence: *sequence,
                item: item.clone(),
                held: run.held.contains(sequence),
                attempts: run.attempts.get(sequence).copied().unwrap_or(0),
            })
            .collect()
    }

    /// The turn in flight of `run`: the oldest queued turn not yet ended (the
    /// sequence of its `TurnQueued`); none when none is open or the run is
    /// not seen.
    pub fn in_flight(&self, run: &Uuid) -> Option<u64> {
        self.runs.get(&run.value[..])?.open.first().copied()
    }

    /// How the run is faced: its enqueue's, driven where it recorded none;
    /// `None` until its enqueue is seen.
    pub fn face(&self, run: &Uuid) -> Option<Face> {
        self.runs.get(&run.value[..])?.face
    }
}

impl Run {
    /// The turn `turn` ended (completed, failed or cut), naming `ids`: it is no
    /// longer open, and neither is a turn the end names every message of (a steer
    /// the engine read inside it).
    fn turn_ended(&mut self, turn: u64, ids: &[String]) {
        self.held.clear();
        let shapes = &self.shapes;
        let rode = |at: &u64| match shapes.get(at) {
            Some(Owing::Turn(queued)) => runs::rode(&queued.message_ids, ids),
            _ => false,
        };
        let along: Vec<u64> = self
            .open
            .iter()
            .copied()
            .filter(|open| *open != turn && rode(open))
            .collect();
        self.open
            .retain(|open| *open != turn && !along.contains(open));
        for at in along {
            self.owed.remove(&at);
            self.held.remove(&at);
        }
    }

    /// `ids` of the owed turn at `turn` are owed no more (fed, or given up):
    /// the rest stays owed.
    fn give_up(&mut self, turn: u64, ids: &[String]) {
        let emptied = match self.owed.get_mut(&turn) {
            Some(Owing::Turn(owed)) => {
                owed.message_ids.retain(|id| !ids.contains(id));
                owed.message_ids.is_empty()
            }
            _ => false,
        };
        if emptied {
            self.owed.remove(&turn);
            self.held.remove(&turn);
            // The count of refusals is kept: it only goes up, so the next refusal is recorded and
            // told under a key of its own.
        }
    }

    /// The engine refused `refused.message_ids` of the turn at
    /// `refused.turn`: it is owed again at that position with just those
    /// messages, held, and counted.
    fn refuse(&mut self, refused: runs::FeedRefused) {
        let again = match self.shapes.get(&refused.turn) {
            Some(Owing::Turn(turn)) => Owing::Turn(OwedTurn {
                message_ids: refused.message_ids,
                ..turn.clone()
            }),
            _ => return,
        };
        self.owed.insert(refused.turn, again);
        // An engine that refused the feed is told again after a turn ends; one
        // that exited holding them is a new engine, offered them at once.
        if !refused.held_lost {
            self.held.insert(refused.turn);
        }
        *self.attempts.entry(refused.turn).or_insert(0) += 1;
    }

    /// Owe `item` at `sequence`, remembering a turn's shape so that
    /// a refusal of part of it can owe the refused part as it was.
    fn owe(&mut self, sequence: u64, item: Owing) {
        self.shapes.insert(sequence, item.clone());
        self.owed.insert(sequence, item);
    }

    fn fold(&mut self, sequence: u64, event: RunEvent) -> bool {
        match event {
            RunEvent::RunEnqueued(enqueued) => {
                self.face = Some(enqueued.face.unwrap_or(Face::Driven));
                self.session = enqueued.session;
            }
            RunEvent::TurnQueued(queued) => {
                self.open.push(sequence);
                self.owe(
                    sequence,
                    Owing::Turn(OwedTurn {
                        resume: queued.resume,
                        message_ids: queued.message_ids,
                        delivery: queued.delivery,
                        session: self.session.clone(),
                        retry: queued.retry,
                    }),
                );
            }
            RunEvent::ClearQueued(queued) => {
                let session = self.session.clone();
                self.owe(
                    sequence,
                    Owing::Clear(OwedClear {
                        clear_id: queued.clear_id,
                        session,
                    }),
                );
            }
            RunEvent::ClearFed(fed) => self
                .owed
                .retain(|_, item| !matches!(item, Owing::Clear(c) if c.clear_id == fed.clear_id)),
            // The engine refused messages of a turn it was fed: they stay owed
            // at the turn's own position, held until a turn ends or the engine
            // starts one, so nothing queued after them overtakes them.
            RunEvent::FeedRefused(refused) => self.refuse(refused),
            // A turn given up is never fed and never ends: it is open no longer, or it would
            // hold back every wake queued after it.
            RunEvent::FeedGaveUp(gave) => {
                self.give_up(gave.turn, &gave.message_ids);
                if !self.owed.contains_key(&gave.turn) {
                    self.open.retain(|open| *open != gave.turn);
                }
            }
            RunEvent::TurnFed(fed) => self.give_up(fed.turn, &fed.message_ids),
            // A turn's end frees the gate.
            // The engine started a turn: what it refused is told again.
            RunEvent::TurnStartedRecorded(_) => self.held.clear(),
            // A terminal's turns are marked only by its capture (claude's Stop
            // hook): a turn ending or failing there frees the gate as a
            // recorded turn end does.
            RunEvent::TurnEnded(_) | RunEvent::TurnFailed(_) => self.held.clear(),
            RunEvent::TurnConcluded(done) => self.turn_ended(done.turn, &done.message_ids),
            RunEvent::StopRequested(stop) => {
                self.owed.insert(
                    sequence,
                    Owing::Stop(OwedStop {
                        reason: stop.reason,
                        requester: stop.requester,
                        cause: stop.cause,
                    }),
                );
            }
            RunEvent::RunEnded(ended) => {
                self.ended = Some(Owed {
                    sequence,
                    item: Owing::End(OwedEnd { cause: ended.cause }),
                    held: false,
                    attempts: 0,
                });
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
#[path = "feed.test.rs"]
mod tests;
