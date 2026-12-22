//! The delivery read model: what each session was sent and what each run's client is owed, in
//! one model (Captain 2026-12-17: the pending messages and the run feed are two views of one
//! per-message state machine, and the model merges them).
//!
//! Two row families, one fold, one projection database, one catch-up:
//!
//! - message rows ([`messages`]): per session, the immutable ledger of what was sent (text,
//!   delivery, sender, reply) and whether a run has recorded it fed. The session's question
//!   ("what is pending for me") is a read of these ([`Delivery::pending`], [`Delivery::sent`],
//!   [`Delivery::has_sent`]).
//! - run-queue rows ([`feed`]): per run, the turns, clears, stop and end its client is owed, in the
//!   order of the sequence that owes each. The runner's question ("what am I owed after N") is a
//!   read of these ([`Delivery::owed`], [`Delivery::in_flight`], [`Delivery::face`]).
//!
//! A run event is decoded once and folded into both families. The streams are caught up one at
//! a time, in no order across them (there is no global position, S-d), so a run's `TurnFed` may
//! be folded before the `MessageSent` it names: the fed ids are kept per run.
//!
//! The model's WAKE is the rows' ([`DeliveryModel::revision_position`]), not the fold's: a fold
//! moves the revision only when it changed a run-queue row or a message became readable, so a
//! runner attached to one run does not wake for every capture event of every run, nor for every
//! session event.
//!
//! It is a [`Held`] on the projector port: the same instance may be registered in the kernel,
//! where a `HandleSync` naming `delivery` is answered the stream's session as a
//! `ctxloom.v1.Session` holding its pending messages. Kept in a projection of its own
//! ([`DeliveryModel::stored`]) each fold commits the rows it changed with the stream's mark and a
//! start restores the model from them, resuming its catch-up from the marks.

use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook, Uuid};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection, ProjectionError, Shape};
use runs::{Face, RunEvent, RUN_DOMAIN};
use sessions::{SessionEvent, SESSION_DOMAIN};

mod feed;
mod feed_stored;
mod messages;
mod messages_stored;

pub use feed::{Owed, OwedClear, OwedEnd, OwedStop, OwedTurn, Owing};
pub use messages::PendingMessage;

/// The delivery model's schema generation.
pub(crate) const SCHEMA: u32 = 6;

/// The model's own database: the message rows (`sessions`, `messages`, `carried`) and the
/// run-queue rows (`feeds`, `owed`).
pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[
        messages_stored::SESSIONS,
        messages_stored::MESSAGES,
        messages_stored::CARRIED,
        feed_stored::FEEDS,
        feed_stored::OWED,
    ],
};

/// The delivery model: the messages sent each session and the queue each run owes its client.
#[derive(Default)]
pub struct Deliveries {
    messages: messages::Pending,
    feed: feed::Feed,
    /// Moves when a run-queue row changed or a message became readable: what the runner service
    /// awaits.
    revision: u64,
}

/// One page of a book as the model folds it.
enum Step<'a> {
    /// A purge's tombstone: the stream is closed.
    Closed,
    /// A domain's event, at its sequence.
    Event(u64, &'a Any),
}

/// The steps of `book`; a framework meta page is no domain's event.
fn steps(book: &EventBook) -> impl Iterator<Item = Step<'_>> {
    book.pages.iter().filter_map(|page| {
        if tombstone::is(page) {
            return Some(Step::Closed);
        }
        match &page.body {
            Some(event_page::Body::Event(event)) => Some(Step::Event(
                page.sequence.map_or(0, |at| at.sequence),
                event,
            )),
            _ => None,
        }
    })
}

impl Deliveries {
    /// An empty model.
    pub fn new() -> Deliveries {
        Deliveries::default()
    }

    /// Fold `book`, one stream's events after the last projected of it, as the projector port
    /// hands it. A tombstone (a purge's `StreamClosed`) closes the stream: what the model held of
    /// it leaves, and what follows starts afresh.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let domain = book.cover.as_ref().map_or("", |c| c.aggregate.as_str());
        let root = messages::root_of(book);
        let session = messages::text_of(&root);
        for step in steps(book) {
            match (domain, step) {
                (RUN_DOMAIN, Step::Closed) => {
                    self.messages.drop_run(&root);
                    self.feed.close_run(&root);
                    self.revision += 1;
                }
                (RUN_DOMAIN, Step::Event(sequence, any)) => {
                    // One decode, two folds.
                    let event = RunEvent::from_any(any)?;
                    self.messages.fold_run(&root, &event);
                    if self.feed.fold_run(&root, sequence, event) {
                        self.revision += 1;
                    }
                }
                (SESSION_DOMAIN, Step::Closed) => self.messages.close_session(&session),
                (SESSION_DOMAIN, Step::Event(_, any)) => {
                    let taken = self.messages.taken;
                    self.messages
                        .fold_session(&session, SessionEvent::from_any(any)?);
                    if self.messages.taken != taken {
                        self.revision += 1;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether `session` (its id text) was ever sent the message `message_id`, whether a run fed
    /// it or the session has closed since: what its stream holds, not what is owed.
    pub fn has_sent(&self, session: &str, message_id: &str) -> bool {
        self.messages.has_sent(session, message_id)
    }

    /// The message `message_id` `session` (its id text) was sent, whether or not a run fed it.
    pub fn sent(&self, session: &str, message_id: &str) -> Option<&PendingMessage> {
        self.messages.sent(session, message_id)
    }

    /// The messages `session` (its id text) was sent and no run has fed, in the order sent;
    /// none once it is closed.
    pub fn pending(&self, session: &str) -> Vec<PendingMessage> {
        self.messages.pending(session)
    }

    /// What the run owes its client after `after`, the last sequence the client handled (0:
    /// none), oldest first. Empty for a run never seen.
    pub fn owed(&self, run: &Uuid, after: u64) -> Vec<Owed> {
        self.feed.owed(run, after)
    }

    /// The turn in flight of `run`: the oldest queued turn not yet ended (the sequence of its
    /// `TurnQueued`); none when none is open or the run is not seen.
    pub fn in_flight(&self, run: &Uuid) -> Option<u64> {
        self.feed.in_flight(run)
    }

    /// How the run is faced: its enqueue's, driven where it recorded none; `None` until its
    /// enqueue is seen.
    pub fn face(&self, run: &Uuid) -> Option<Face> {
        self.feed.face(run)
    }
}

impl Model for Deliveries {
    const NAME: &'static str = "delivery";
    const SHAPE: Option<Shape> = Some(SHAPE);

    fn revision(&self) -> u64 {
        self.revision
    }

    fn row_changes(&self) -> Vec<Op> {
        let mut ops = self.messages.row_changes();
        ops.extend(self.feed.row_changes());
        ops
    }

    fn rows_saved(&mut self) {
        self.messages.rows_saved();
        self.feed.rows_saved();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        self.messages.rows_restore(docs.clone())?;
        self.feed.rows_restore(docs)
    }

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        Deliveries::project(self, book)
    }

    /// The stream's session (a run stream's, its run's session) as the resource holding its
    /// pending messages.
    fn view(&self, cover: &Cover) -> Option<Any> {
        self.messages.view(cover)
    }
}

/// The model on angzarr-embedded's projector port: every clone is the same fold ([`Held`]), so
/// one instance can be both a catch-up's and the kernel's.
#[derive(Clone, Default)]
pub struct DeliveryModel(Held<Deliveries>);

impl DeliveryModel {
    /// The model kept in `store`: restored from its rows, its catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<DeliveryModel, ProjectionError> {
        Held::stored(fill, store).map(DeliveryModel)
    }

    /// An empty model whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> DeliveryModel {
        DeliveryModel(Held::new(Some(fill)))
    }

    /// Where a catch-up of the model resumes: its stored marks; none when held in memory only.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the model's last commit to its projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// The model, locked.
    pub fn delivery(&self) -> Lock<'_, Deliveries> {
        self.0.lock()
    }

    /// `read` given the model, locked on the blocking side: for a caller that is a task, which
    /// must not wait on the lock from an async worker.
    pub async fn read_off_worker<R: Send + 'static>(
        &self,
        read: impl FnOnce(&Deliveries) -> R + Send + 'static,
    ) -> R {
        self.0.read_off_worker(read).await
    }

    /// The model's position: it moves each time a change is announced, so a reader that read the
    /// model at a position awaits [`Self::changed`] from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// Resolves, with the new position, once the model's position is past `since`.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, Deliveries> {
        self.0.changed(since)
    }

    /// The rows' position: it moves only when a fold changed a run-queue row or made a message
    /// readable, never back. What a runner's feed awaits.
    pub fn revision_position(&self) -> u64 {
        self.0.revision_position()
    }

    /// Resolves, with the new rows' position, once it is past `since`: not woken by a fold that
    /// left the rows (a capture event, a session event that sent no message).
    pub fn revised(&self, since: u64) -> held_projection::Changed<'_, Deliveries> {
        self.0.revised(since)
    }
}

impl held_projection::Behindness for DeliveryModel {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for DeliveryModel {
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

/// An empty model on the projector port, held in memory, to catch up from a store.
pub fn catch_up() -> CatchUp<DeliveryModel> {
    caught_up(DeliveryModel::default())
}

/// `model` caught up from a store: its catch-up, sharing its fold with the kernel's inline one
/// (a page already folded is not folded again).
pub fn caught_up(model: DeliveryModel) -> CatchUp<DeliveryModel> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the delivery model reads the session and run domains")
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<Deliveries as Model>::NAME)
}

/// The domains the delivery model folds.
pub const SOURCES: [&str; 2] = [SESSION_DOMAIN, RUN_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
