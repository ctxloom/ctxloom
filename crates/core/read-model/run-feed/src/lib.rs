//! The run feed: a read model a projector folds from the run streams. It
//! answers, for one run, what its runner client is still owed after a
//! sequence it has handled: the turns queued and not yet fed
//! (`TurnQueued` without its `TurnFed`), a stop requested, and the run's end.
//!
//! The list is ordered by the sequence of the event that owes each item, and
//! the client's own `resume_after` bounds it: an `after` of 0 means the
//! client has handled none, so everything owed is listed; any other `after`
//! lists the items past it. A client's answer to an item is keyed by the
//! item's sequence, so a refold from the start of the run (the model is
//! rebuilt at daemon start, as every held read model is) that lists an item
//! the client already answered is a duplicate answer, not a second act.
//!
//! The fold has no side effect: it records what each page says and acts on
//! nothing. RunEnded ends the list: a run that ended owes its client the end
//! alone, and nothing past it.
//!
//! It is a held projection ([`RunFeed`]), driven by the kernel's inline fold
//! and the daemon's catch-up as one instance. Started over a projection of its own
//! ([`RunFeed::stored`]) it keeps what each run owes in rows written with each fold,
//! restores them at a start (nothing refolds from sequence 0) and answers a turn
//! prep's question, what is owed after a sequence, from them ([`RunFeed::owed_stored`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook, Uuid};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler};
use held_projection::{Held, Lock, Model};
use projection_ports::{Cell, Doc, Op, Projection, ProjectionError, Query, Shape};
use runs::{EndCause, Face, Requester, RunEvent, TurnDelivery, RUN_DOMAIN};

mod stored;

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
    /// A queued turn, not yet fed.
    Turn(OwedTurn),
    /// Messages joined to the turn in flight, not yet fed: a steer.
    Join(OwedJoin),
    /// The turn in flight is asked to be cut, and has not ended yet.
    Interrupt(OwedInterrupt),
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
    pub prompt_ref: String,
    pub resume: bool,
    pub message_ids: Vec<String>,
    pub delivery: TurnDelivery,
    /// The session the turn is addressed to.
    pub session: String,
}

/// A steer as its `MessagesJoined` recorded it: the messages, and the turn
/// they ride (the sequence of its `TurnQueued`).
#[derive(Clone, Debug, PartialEq)]
pub struct OwedJoin {
    pub turn: u64,
    pub message_ids: Vec<String>,
    /// The session the turn is addressed to.
    pub session: String,
}

/// An interrupt as its `InterruptRequested` recorded it: the turn to cut
/// (the sequence of its `TurnQueued`).
#[derive(Clone, Debug, PartialEq)]
pub struct OwedInterrupt {
    pub turn: u64,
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
struct Run {
    /// How the run is faced, once its enqueue is seen; an enqueue that
    /// recorded none reads as driven.
    face: Option<Face>,
    /// Turns and stops owed, by the sequence that owes them.
    owed: BTreeMap<u64, Owing>,
    ended: Option<Owed>,
    /// The turns queued and not ended, oldest first, by the sequence of their
    /// `TurnQueued`: the first is the turn in flight.
    open: Vec<u64>,
    /// The session each queued turn is addressed to, by that sequence, so a
    /// steer joined to it names it.
    sessions: BTreeMap<u64, String>,
    /// Each turn and steer as it was owed, by the sequence that owed it, kept
    /// after it is fed so a refusal of part of it owes that part as it was.
    shapes: BTreeMap<u64, Owing>,
    /// The owed turns and steers the engine refused, until a turn ends or the
    /// engine starts one.
    held: std::collections::BTreeSet<u64>,
    /// How many times the engine refused each owed turn or steer.
    attempts: BTreeMap<u64, u32>,
}

/// The feeds of every run, by run stream root.
#[derive(Default)]
pub struct Feed {
    runs: BTreeMap<Vec<u8>, Run>,
    /// The runs folded since their rows were last committed.
    dirty: BTreeSet<Vec<u8>>,
}

impl Feed {
    pub fn new() -> Feed {
        Feed::default()
    }

    /// Fold `book`, one stream's events after the last projected of it. A
    /// tombstone (a purge's `StreamClosed`) closes the stream: what the feed
    /// held of the run leaves, and what follows starts afresh.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let cover = book.cover.clone().unwrap_or_default();
        if cover.aggregate != RUN_DOMAIN {
            return Ok(());
        }
        let root = cover
            .root
            .as_ref()
            .map(|root| root.value.to_vec())
            .unwrap_or_default();
        for page in &book.pages {
            if tombstone::is(page) {
                self.runs.remove(&root);
                self.dirty.insert(root.clone());
                continue;
            }
            if let Some(event_page::Body::Event(any)) = &page.body {
                let event = RunEvent::from_any(any)?;
                self.runs
                    .entry(root.clone())
                    .or_default()
                    .fold(page.sequence.map_or(0, |at| at.sequence), event);
                self.dirty.insert(root.clone());
            }
        }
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
    /// The turn `turn` ended (completed, failed or cut): it is no longer open,
    /// and an interrupt asked of it is moot.
    fn turn_ended(&mut self, turn: u64) {
        self.held.clear();
        self.open.retain(|open| *open != turn);
        self.owed
            .retain(|_, item| !matches!(item, Owing::Interrupt(cut) if cut.turn == turn));
    }

    /// `ids` of the owed turn or steer at `turn` are owed no more (fed, or
    /// given up): the rest stays owed.
    fn give_up(&mut self, turn: u64, ids: &[String]) {
        let emptied = match self.owed.get_mut(&turn) {
            Some(Owing::Turn(owed)) => {
                owed.message_ids.retain(|id| !ids.contains(id));
                owed.message_ids.is_empty()
            }
            Some(Owing::Join(owed)) => {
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

    /// The engine refused `refused.message_ids` of the turn or steer at
    /// `refused.turn`: it is owed again at that position with just those
    /// messages, held, and counted.
    fn refuse(&mut self, refused: runs::FeedRefused) {
        let again = match self.shapes.get(&refused.turn) {
            Some(Owing::Turn(turn)) => Owing::Turn(OwedTurn {
                message_ids: refused.message_ids,
                ..turn.clone()
            }),
            Some(Owing::Join(join)) => Owing::Join(OwedJoin {
                message_ids: refused.message_ids,
                ..join.clone()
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

    /// Owe `item` at `sequence`, remembering a turn's or steer's shape so that
    /// a refusal of part of it can owe the refused part as it was.
    fn owe(&mut self, sequence: u64, item: Owing) {
        self.shapes.insert(sequence, item.clone());
        self.owed.insert(sequence, item);
    }

    fn fold(&mut self, sequence: u64, event: RunEvent) {
        match event {
            RunEvent::RunEnqueued(enqueued) => {
                self.face = Some(enqueued.face.unwrap_or(Face::Driven));
            }
            RunEvent::TurnQueued(queued) => {
                self.open.push(sequence);
                self.sessions.insert(sequence, queued.session.clone());
                self.owe(
                    sequence,
                    Owing::Turn(OwedTurn {
                        prompt_ref: queued.prompt_ref,
                        resume: queued.resume,
                        message_ids: queued.message_ids,
                        delivery: queued.delivery,
                        session: queued.session,
                    }),
                );
            }
            RunEvent::MessagesJoined(joined) => {
                let session = self.sessions.get(&joined.turn).cloned().unwrap_or_default();
                self.owe(
                    sequence,
                    Owing::Join(OwedJoin {
                        turn: joined.turn,
                        message_ids: joined.message_ids,
                        session,
                    }),
                );
            }
            RunEvent::ClearQueued(queued) => self.owe(
                sequence,
                Owing::Clear(OwedClear {
                    clear_id: queued.clear_id,
                    session: queued.session,
                }),
            ),
            RunEvent::ClearFed(fed) => self
                .owed
                .retain(|_, item| !matches!(item, Owing::Clear(c) if c.clear_id == fed.clear_id)),
            RunEvent::InterruptRequested(interrupt) => {
                self.owed.insert(
                    sequence,
                    Owing::Interrupt(OwedInterrupt {
                        turn: interrupt.turn,
                    }),
                );
            }
            // The engine refused messages of a turn it was fed: they stay owed
            // at the turn's own position, held until a turn ends or the engine
            // starts one, so nothing queued after them overtakes them.
            RunEvent::FeedRefused(refused) => self.refuse(refused),
            RunEvent::FeedGaveUp(gave) => self.give_up(gave.turn, &gave.message_ids),
            RunEvent::TurnFed(fed) => self.give_up(fed.turn, &fed.message_ids),
            // A turn's end frees the gate and ends the cut asked of it.
            // The engine started a turn: what it refused is told again.
            RunEvent::TurnStartedRecorded(_) => self.held.clear(),
            // A terminal's turns are marked only by its capture (claude's Stop
            // hook): a turn ending or failing there frees the gate as a
            // recorded turn end does.
            RunEvent::TurnEnded(_) | RunEvent::TurnFailed(_) => self.held.clear(),
            RunEvent::TurnCompletedRecorded(done) => self.turn_ended(done.turn),
            RunEvent::TurnFailedRecorded(failed) => self.turn_ended(failed.turn),
            RunEvent::TurnInterrupted(cut) => self.turn_ended(cut.turn),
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
            _ => {}
        }
    }
}

impl Model for Feed {
    const NAME: &'static str = "run-feed";
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn row_changes(&self) -> Vec<Op> {
        self.dirty
            .iter()
            .flat_map(|root| stored::ops_for(root, self.runs.get(root)))
            .collect()
    }

    fn rows_saved(&mut self) {
        self.dirty.clear();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        self.runs = stored::restore(docs)?;
        Ok(())
    }

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        Feed::project(self, book)
    }

    /// The model answers no resource for a stream: the runner service reads it.
    fn view(&self, _: &Cover) -> Option<Any> {
        None
    }
}

/// The run feed as a held projection: every clone is the same fold
/// ([`Held`]), so the kernel's inline fold and the daemon's start-up
/// catch-up drive one instance.
#[derive(Clone, Default)]
pub struct RunFeed(Held<Feed>);

impl RunFeed {
    /// An empty feed whose gaps are read through `fill`.
    pub fn filled(fill: std::sync::Arc<dyn held_projection::Fill>) -> RunFeed {
        RunFeed(Held::new(Some(fill)))
    }

    /// An empty feed kept in `store`: restored from its rows, its catch-up resuming from the
    /// marks committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn held_projection::Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<RunFeed, ProjectionError> {
        Held::stored(fill, store).map(RunFeed)
    }

    /// What `run` owes its client after `after` (0: none handled), read from the feed's
    /// projection: a turn prep's question, and the start's. The answer is the in-memory
    /// feed's ([`Feed::owed`]); an in-memory feed, which keeps no rows, answers none.
    pub fn owed_stored(&self, run: &Uuid, after: u64) -> Result<Vec<Owed>, ProjectionError> {
        let Some(store) = self.0.projection() else {
            return Ok(Vec::new());
        };
        let name = Cell::Text(hex::encode(&run.value));
        let rows = Query::all("owed")
            .whose("run", name.clone())
            .whose("ended", Cell::Integer(0))
            .ordered_by("sequence");
        let rows = if after == 0 {
            rows
        } else {
            rows.past("sequence", i64::try_from(after).unwrap_or(i64::MAX))
        };
        let ended = Query::all("owed")
            .whose("run", name)
            .whose("ended", Cell::Integer(1));
        stored::queried(store.query(&rows)?, store.query(&ended)?, after)
    }

    /// Where a catch-up of the feed resumes: its stored marks; none for an in-memory feed.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the feed's last commit to its projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// The feed, locked.
    pub fn feed(&self) -> Lock<'_, Feed> {
        self.0.lock()
    }

    /// `read` given the feed, locked on the blocking side: for a caller that
    /// is a task, which must not wait on the lock from an async worker.
    pub async fn read_off_worker<R: Send + 'static>(
        &self,
        read: impl FnOnce(&Feed) -> R + Send + 'static,
    ) -> R {
        self.0.read_off_worker(read).await
    }

    /// The model's position: it moves each time a change is announced, so a
    /// reader that read the model at a position awaits [`Self::changed`]
    /// from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: a future, so a watch is a task and parks no thread.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, Feed> {
        self.0.changed(since)
    }
}

impl held_projection::Behindness for RunFeed {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for RunFeed {
    fn name(&self) -> &str {
        self.0.name()
    }

    async fn dispatch(&self, request: &ProjectRequest) -> Result<ProjectResponse, CodedError> {
        self.0.dispatch(request).await
    }

    /// The read model keeps its own position when it keeps a projection of its own.
    fn keeper(&self) -> Option<&dyn angzarr_embedded::angzarr_router::router::PositionKeeper> {
        self.0.keeper()
    }
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<Feed as Model>::NAME)
}

/// The domains the run feed folds.
pub const SOURCES: [&str; 1] = [RUN_DOMAIN];

/// An empty feed on the projector port, held in memory, to catch up from a
/// store.
pub fn catch_up() -> CatchUp<RunFeed> {
    caught_up(RunFeed::default())
}

/// `model` caught up from a store: its catch-up, sharing its fold with the kernel's inline one
/// (a page already folded is not folded again).
pub fn caught_up(model: RunFeed) -> CatchUp<RunFeed> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the run feed reads the run domain")
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
