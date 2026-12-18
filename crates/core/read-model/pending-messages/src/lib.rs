//! The pending messages (D28 K3): a read model a projector folds from the
//! session and run streams.
//!
//! A message is PENDING from its `MessageSent` on the recipient session until
//! a run of the session records it fed: a `TurnFed` naming it (recorded BEFORE
//! the hand to the engine, rule 6), or the engine's own start, end or cut of a
//! turn naming it. Being carried by a queued turn, or joined to the turn in
//! flight, is not enough: a terminal turn no client feeds stays pending, and so
//! does a message whose turn was refused. A `FeedRefused` naming it makes it
//! pending again, and so does its run's end for what the end owes
//! (`RunEnded.unfinished`, the ONE decision of redelivery, which the session's
//! requeue takes too). A session's close drops what it still has pending (no
//! turn will feed it: the record of it stays in the stream).
//!
//! The streams are caught up one at a time, in no order across them (there is
//! no global position, S-d), so a run's `TurnFed` may be folded before the
//! `MessageSent` it names: the fed ids are kept per run, and a message is
//! pending when no run of its session fed it, whichever came first.
//!
//! The model is also the ledger from a message id to what was sent (its text,
//! delivery, sender), pending or not: the feed frames its text from it.
//! Nothing decides from it: the run's turn gate and the command ids
//! (`send:<message_id>`, `fed:<run>:<turn>:<first id>:<count>`) decide.
//! `session show` lists what is pending (D30).
//!
//! It is HELD in memory, and kept in a projection of its own where it is started over one
//! ([`PendingMessages::stored`]): each fold commits the rows it changed with the stream's mark,
//! a start restores the model from them and resumes its catch-up from the marks (nothing
//! refolds from sequence 0), and a turn prep asks the rows which messages are undelivered
//! ([`PendingMessages::undelivered`]). Held in memory only ([`catch_up`] is a `CatchUp::new`)
//! it is rebuilt from each stream's start by a process's first step, like `pending-launches`. On the
//! projector port it is a [`Held`] (S32): the same instance may also be
//! registered in the kernel, where a `HandleSync` naming `pending-messages`
//! is answered the stream's session as a `ctxloom.v1.Session` holding
//! its pending messages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Cell, Doc, Op, Projection, ProjectionError, Query, Shape};
use runs::{RunEvent, RUN_DOMAIN};
use sessions::{Delivery, SessionEvent, SessionRef, SESSION_DOMAIN};

mod stored;

/// A message sent a session that no run has recorded fed yet.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingMessage {
    pub message_id: String,
    pub delivery: Delivery,
    pub text: String,
    /// The session that sent it; `None`: the user.
    pub sender: Option<SessionRef>,
    /// The id of the message it answers.
    pub in_reply_to: Option<String>,
    /// The turn its sender was in when it sent it, as the daemon stamped it;
    /// none when unknown.
    pub sender_turn: Option<sessions::SenderTurn>,
}

/// One session's messages, as its stream holds them.
#[derive(Default)]
struct Inbound {
    /// Every message sent it, in the order sent.
    sent: Vec<PendingMessage>,
    /// Closed: nothing it was sent is owed any more.
    closed: bool,
    /// The ids of `sent`, to tell a sent message from an unknown id.
    sent_ids: BTreeSet<String>,
    /// The ids sent and not fed by a run: what is
    /// pending while the session is open. Kept by the fold, so what is owed
    /// is read, not searched for.
    unsettled: BTreeSet<String>,
    /// The positions in `sent` of each message id.
    ords: BTreeMap<String, Vec<usize>>,
}

/// What changed since the projection was last written.
#[derive(Default)]
struct Dirty {
    /// Messages, by session and position sent.
    messages: BTreeSet<(String, usize)>,
    /// Sessions whose document (closed) changed.
    sessions: BTreeSet<String>,
    /// Sessions a tombstone forgot.
    dropped: BTreeSet<String>,
    /// Run streams recorded (or forgotten), by root.
    runs: BTreeSet<Vec<u8>>,
}

impl Dirty {
    /// Every row of the message `id` of `session`: its state changed.
    fn touch(&mut self, inbound: &Inbound, session: &str, id: &str) {
        for at in inbound.ords.get(id).into_iter().flatten() {
            self.messages.insert((session.to_string(), *at));
        }
        self.sessions.insert(session.to_string());
    }
}

/// What one run stream says: its session, and the message ids it recorded
/// fed (or whose turn the engine started or ended).
#[derive(Default)]
struct Carried {
    session: String,
    ids: BTreeSet<String>,
    /// The run ended: it feeds no more.
    ended: bool,
    /// The ids `ids` gained (`true`) or lost (`false`) since the fold last
    /// drained it: what keeps [`Pending::fed_by`] right.
    delta: Vec<(String, bool)>,
}

impl Carried {
    /// `ids` were recorded fed, or the engine started, ended or cut their
    /// turn: they are owed no more. A run that ended feeds none.
    fn fed(&mut self, ids: &[String]) {
        if self.ended {
            return;
        }
        for id in ids {
            if self.ids.insert(id.clone()) {
                self.delta.push((id.clone(), true));
            }
        }
    }

    /// The engine refused `ids` the feed gave it: owed again.
    fn refused(&mut self, ids: &[String]) {
        self.drop_ids(ids);
    }

    /// The run ended: it feeds no more, and `unfinished` (the ONE decision of
    /// what is owed again, also the session's requeue) is pending again for
    /// the session's next run.
    fn end(&mut self, unfinished: &[String]) {
        self.ended = true;
        self.drop_ids(unfinished);
    }

    fn drop_ids(&mut self, ids: &[String]) {
        for id in ids {
            if self.ids.remove(id) {
                self.delta.push((id.clone(), false));
            }
        }
    }
}

/// The pending messages.
#[derive(Default)]
pub struct Pending {
    /// Each session's messages, by its id text.
    sessions: BTreeMap<String, Inbound>,
    /// Each run stream's fed ids, by its root.
    runs: BTreeMap<Vec<u8>, Carried>,
    /// How many runs fed each message id, by the session they name: what
    /// the fold keeps so that whether a message is fed is a lookup, not
    /// a scan of every run ever folded.
    fed_by: BTreeMap<String, BTreeMap<String, usize>>,
    /// The sessions with something pending: open, and a message unsettled.
    owing: BTreeSet<String>,
    /// What changed since the last commit to the projection.
    dirty: Dirty,
    /// Units of read work done (sessions visited, runs examined): the seam
    /// the cost tests count.
    #[cfg(test)]
    work: std::sync::atomic::AtomicUsize,
}

fn root_of(book: &EventBook) -> Vec<u8> {
    book.cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .map(|root| root.value.to_vec())
        .unwrap_or_default()
}

/// A stream root as the text a run names its session by.
fn text_of(root: &[u8]) -> String {
    uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

impl Pending {
    /// An empty model.
    pub fn new() -> Pending {
        Pending::default()
    }

    /// Fold `book`, one stream's events after the last projected of it, as the
    /// projector port hands it. A tombstone (a purge's `StreamClosed`) closes
    /// the stream: what the model held of it leaves, and what follows starts
    /// afresh.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let domain = book.cover.as_ref().map_or("", |c| c.aggregate.as_str());
        let root = root_of(book);
        let session = text_of(&root);
        for step in steps(book) {
            match (domain, step) {
                (RUN_DOMAIN, Step::Closed) => self.drop_run(&root),
                (RUN_DOMAIN, Step::Event(event)) => {
                    self.fold_run(&root, RunEvent::from_any(event)?);
                }
                (SESSION_DOMAIN, Step::Closed) => {
                    self.sessions.remove(&session);
                    self.owing.remove(&session);
                    self.dirty.messages.retain(|(of, _)| *of != session);
                    self.dirty.sessions.remove(&session);
                    self.dirty.dropped.insert(session.clone());
                }
                (SESSION_DOMAIN, Step::Event(event)) => {
                    self.fold_session(&session, SessionEvent::from_any(event)?);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fold_run(&mut self, root: &[u8], event: RunEvent) {
        let relevant = matches!(
            event,
            RunEvent::RunEnqueued(_)
                | RunEvent::TurnFed(_)
                | RunEvent::FeedRefused(_)
                | RunEvent::TurnStartedRecorded(_)
                | RunEvent::TurnCompletedRecorded(_)
                | RunEvent::TurnFailedRecorded(_)
                | RunEvent::TurnInterrupted(_)
                | RunEvent::RunEnded(_)
        );
        if !relevant {
            return;
        }
        self.dirty.runs.insert(root.to_vec());
        let run = self.runs.entry(root.to_vec()).or_default();
        let session_before = run.session.clone();
        match event {
            RunEvent::RunEnqueued(enqueued) => run.session = enqueued.session,
            RunEvent::TurnFed(fed) => run.fed(&fed.message_ids),
            RunEvent::FeedRefused(refused) => run.refused(&refused.message_ids),
            // The engine started or ended the turn: it was fed, whether or
            // not the fed record followed.
            RunEvent::TurnStartedRecorded(started) => run.fed(&started.message_ids),
            RunEvent::TurnCompletedRecorded(completed) => run.fed(&completed.message_ids),
            // A turn failed by the loss of its host says nothing of a feed.
            RunEvent::TurnFailedRecorded(failed)
                if failed.class != runs::TurnFailureClass::RunnerLost =>
            {
                run.fed(&failed.message_ids);
            }
            RunEvent::TurnInterrupted(cut) => run.fed(&cut.message_ids),
            RunEvent::RunEnded(ended) => run.end(&ended.unfinished),
            _ => {}
        }
        let delta = std::mem::take(&mut run.delta);
        let session = run.session.clone();
        let moved: Vec<String> = if session == session_before {
            Vec::new()
        } else {
            run.ids.iter().cloned().collect()
        };
        for id in moved {
            self.unfeed(&session_before, &id);
            self.feed(&session, &id);
        }
        for (id, gained) in delta {
            if gained {
                self.feed(&session, &id);
            } else {
                self.unfeed(&session, &id);
            }
        }
    }

    /// A tombstoned run stream: what it fed is fed no more.
    fn drop_run(&mut self, root: &[u8]) {
        self.dirty.runs.insert(root.to_vec());
        if let Some(run) = self.runs.remove(root) {
            for id in &run.ids {
                self.unfeed(&run.session, id);
            }
        }
    }

    /// One more run of `session` fed `id`.
    fn feed(&mut self, session: &str, id: &str) {
        let count = self
            .fed_by
            .entry(session.to_string())
            .or_default()
            .entry(id.to_string())
            .or_insert(0);
        *count += 1;
        if *count == 1 {
            if let Some(inbound) = self.sessions.get_mut(session) {
                inbound.unsettled.remove(id);
                self.dirty.touch(inbound, session, id);
                self.refresh(session);
            }
        }
    }

    /// One run fewer of `session` fed `id`; with none left it is pending
    /// again, if it was sent.
    fn unfeed(&mut self, session: &str, id: &str) {
        let Some(ids) = self.fed_by.get_mut(session) else {
            return;
        };
        let Some(count) = ids.get_mut(id) else {
            return;
        };
        *count -= 1;
        if *count > 0 {
            return;
        }
        ids.remove(id);
        if ids.is_empty() {
            self.fed_by.remove(session);
        }
        if let Some(inbound) = self.sessions.get_mut(session) {
            if inbound.sent_ids.contains(id) {
                inbound.unsettled.insert(id.to_string());
                self.dirty.touch(inbound, session, id);
            }
            self.refresh(session);
        }
    }

    /// Bring `owing` up to what `session`'s inbound says.
    fn refresh(&mut self, session: &str) {
        let owes = self
            .sessions
            .get(session)
            .is_some_and(|inbound| !inbound.closed && !inbound.unsettled.is_empty());
        if owes {
            self.owing.insert(session.to_string());
        } else {
            self.owing.remove(session);
        }
    }

    /// `message` sent `session`: pending unless a run of it fed it already.
    fn take_message(&mut self, session: &str, message: PendingMessage) {
        let fed = self.fed_in(session, &message.message_id);
        let inbound = self.sessions.entry(session.to_string()).or_default();
        inbound.sent_ids.insert(message.message_id.clone());
        if !fed {
            inbound.unsettled.insert(message.message_id.clone());
        }
        let at = inbound.sent.len();
        inbound
            .ords
            .entry(message.message_id.clone())
            .or_default()
            .push(at);
        inbound.sent.push(message);
        self.dirty.messages.insert((session.to_string(), at));
        self.dirty.sessions.insert(session.to_string());
    }

    fn fold_session(&mut self, session: &str, event: SessionEvent) {
        match event {
            SessionEvent::MessageSent(sent) => self.take_message(
                session,
                PendingMessage {
                    message_id: sent.message_id,
                    delivery: sent.delivery,
                    text: sent.text,
                    sender: sent.sender,
                    in_reply_to: sent.in_reply_to,
                    sender_turn: sent.sender_turn,
                },
            ),
            // The launch's first task is no `MessageSent`: the launch holds
            // its text, a wake from the user, under the id it names.
            SessionEvent::AgentLaunched(launched) if !launched.first_task.is_empty() => {
                let text = launched.launch.map(|l| l.prompt).unwrap_or_default();
                self.take_message(
                    session,
                    PendingMessage {
                        message_id: launched.first_task,
                        delivery: Delivery::Wake,
                        text,
                        sender: None,
                        in_reply_to: None,
                        sender_turn: None,
                    },
                );
            }
            SessionEvent::SessionClosed(_) => {
                self.sessions.entry(session.to_string()).or_default().closed = true;
                self.dirty.sessions.insert(session.to_string());
            }
            // An explicit resume reopened it: it takes work again, as the
            // aggregate folds it.
            SessionEvent::SessionReopened(_) => {
                self.sessions.entry(session.to_string()).or_default().closed = false;
                self.dirty.sessions.insert(session.to_string());
            }
            _ => return,
        }
        self.refresh(session);
    }

    /// Whether a run of `session` fed `message_id`.
    fn fed_in(&self, session: &str, message_id: &str) -> bool {
        self.fed_by
            .get(session)
            .is_some_and(|ids| ids.contains_key(message_id))
    }

    /// Whether `session` (its id text) was ever sent the message
    /// `message_id`, whether a run fed it or the
    /// session has closed since: what its stream holds, not what is owed.
    pub fn has_sent(&self, session: &str, message_id: &str) -> bool {
        self.sessions
            .get(session)
            .is_some_and(|inbound| inbound.sent.iter().any(|m| m.message_id == message_id))
    }

    /// The message `message_id` `session` (its id text) was sent, whether or
    /// not a run fed it.
    pub fn sent(&self, session: &str, message_id: &str) -> Option<&PendingMessage> {
        self.sessions
            .get(session)?
            .sent
            .iter()
            .find(|m| m.message_id == message_id)
    }

    /// The messages `session` (its id text) was sent and no run has fed,
    /// in the order sent; none once it is closed.
    pub fn pending(&self, session: &str) -> Vec<PendingMessage> {
        #[cfg(test)]
        self.work.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(inbound) = self.sessions.get(session) else {
            return Vec::new();
        };
        if inbound.closed {
            return Vec::new();
        }
        inbound
            .sent
            .iter()
            .filter(|message| inbound.unsettled.contains(&message.message_id))
            .cloned()
            .collect()
    }

    /// Every session with a message pending, by its id text, and its pending
    /// messages: what a driver acts on.
    pub fn owed(&self) -> Vec<(String, Vec<PendingMessage>)> {
        self.owing
            .iter()
            .map(|session| (session.clone(), self.pending(session)))
            .collect()
    }
}

/// One page of a book as the model folds it.
enum Step<'a> {
    /// A purge's tombstone: the stream is closed.
    Closed,
    /// A domain's event.
    Event(&'a angzarr_embedded::Any),
}

/// The steps of `book`; a framework meta page is no domain's event.
fn steps(book: &EventBook) -> impl Iterator<Item = Step<'_>> {
    book.pages.iter().filter_map(|page| {
        if tombstone::is(page) {
            return Some(Step::Closed);
        }
        match &page.body {
            Some(event_page::Body::Event(event)) => Some(Step::Event(event)),
            _ => None,
        }
    })
}

/// The model's view of a stream (S32): the session it is of (a run stream's,
/// its run's session), as the resource message, holding its pending
/// messages. A sender is not named yet (its resource name needs its harps,
/// which this model does not hold).
fn view_of(pending: &Pending, cover: &Cover) -> Option<Any> {
    let root = cover.root.as_ref().map(|r| r.value.to_vec())?;
    let session = match cover.aggregate.as_str() {
        SESSION_DOMAIN => text_of(&root),
        RUN_DOMAIN => pending.runs.get(&root)?.session.clone(),
        _ => return None,
    };
    let view = daemon_proto::v1::Session {
        uid: session.clone(),
        pending: pending
            .pending(&session)
            .into_iter()
            .map(|message| daemon_proto::v1::PendingMessage {
                message_id: message.message_id,
                delivery: sessions::delivery_word(message.delivery).to_string(),
                text: message.text,
                sender: String::new(),
                in_reply_to: message.in_reply_to,
            })
            .collect(),
        ..daemon_proto::v1::Session::default()
    };
    Any::from_msg(&view).ok()
}

impl Model for Pending {
    const NAME: &'static str = "pending-messages";
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn row_changes(&self) -> Vec<Op> {
        let mut ops = Vec::new();
        for session in &self.dirty.dropped {
            ops.extend(stored::drop_session(session));
        }
        for session in &self.dirty.sessions {
            if let Some(inbound) = self.sessions.get(session) {
                ops.push(stored::session_ops(session, inbound));
            }
        }
        for (session, at) in &self.dirty.messages {
            let row = self
                .sessions
                .get(session)
                .and_then(|inbound| stored::message_op(session, *at, inbound));
            ops.extend(row);
        }
        for root in &self.dirty.runs {
            ops.push(stored::run_op(root, self.runs.get(root)));
        }
        ops
    }

    fn rows_saved(&mut self) {
        self.dirty = Dirty::default();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        let (sessions, runs) = stored::restore(docs)?;
        self.sessions = sessions;
        self.runs = runs;
        for (root, run) in &self.runs {
            let _ = root;
            for id in &run.ids {
                *self
                    .fed_by
                    .entry(run.session.clone())
                    .or_default()
                    .entry(id.clone())
                    .or_insert(0) += 1;
            }
        }
        let names: Vec<String> = self.sessions.keys().cloned().collect();
        for session in names {
            self.refresh(&session);
        }
        Ok(())
    }

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        Pending::project(self, book)
    }

    fn view(&self, cover: &Cover) -> Option<Any> {
        view_of(self, cover)
    }
}

/// The model on angzarr-embedded's projector port: every clone is the same
/// fold ([`Held`]), so one instance can be both a catch-up's and the
/// kernel's.
#[derive(Clone, Default)]
pub struct PendingMessages(Held<Pending>);

impl PendingMessages {
    /// The model kept in `store`: restored from its rows, its catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<PendingMessages, ProjectionError> {
        Held::stored(fill, store).map(PendingMessages)
    }

    /// The messages `session` (its id text) was sent that no run has fed and no delivery has
    /// settled, in the order sent, read from the model's projection: a turn prep's question, and
    /// the start's. It is [`Pending::pending`], as the rows hold it; a model kept in memory
    /// only, which has no rows, answers none.
    pub fn undelivered(&self, session: &str) -> Result<Vec<PendingMessage>, ProjectionError> {
        let Some(store) = self.0.projection() else {
            return Ok(Vec::new());
        };
        let name = Cell::Text(session.to_string());
        for doc in store.query(&Query::all("sessions").whose("session", name.clone()))? {
            if stored::closed(&doc)? {
                return Ok(Vec::new());
            }
        }
        let rows = Query::all("messages")
            .whose("session", name)
            .whose("unsettled", Cell::Integer(1))
            .ordered_by("ord");
        stored::messages_of(store.query(&rows)?)
    }

    /// Where a catch-up of the model resumes: its stored marks; none when held in memory only.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the model's last commit to its projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// An empty model whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> PendingMessages {
        PendingMessages(Held::new(Some(fill)))
    }

    /// The model, locked.
    pub fn pending(&self) -> Lock<'_, Pending> {
        self.0.lock()
    }

    /// `read` given the model, locked on the blocking side: for a caller that
    /// is a task, which must not wait on the lock from an async worker.
    pub async fn read_off_worker<R: Send + 'static>(
        &self,
        read: impl FnOnce(&Pending) -> R + Send + 'static,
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
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, Pending> {
        self.0.changed(since)
    }
}

impl held_projection::Behindness for PendingMessages {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for PendingMessages {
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

/// An empty model on the projector port, held in memory, to catch up from a
/// store.
pub fn catch_up() -> CatchUp<PendingMessages> {
    caught_up(PendingMessages::default())
}

/// `model` caught up from a store: its catch-up, sharing its fold (S32).
pub fn caught_up(model: PendingMessages) -> CatchUp<PendingMessages> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the pending messages read the session and run domains")
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<Pending as Model>::NAME)
}

pub const SOURCES: [&str; 2] = [SESSION_DOMAIN, RUN_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
