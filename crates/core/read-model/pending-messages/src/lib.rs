//! The pending messages (D28 K3) and the buffer of recorded, unfed turns: a
//! read model a projector folds from the session and run streams.
//!
//! A message is PENDING from its `MessageSent` on the recipient session until
//! a `TurnQueued` on one of the session's runs (or a `MessagesJoined`) carries
//! its id; a session's close drops what it still has pending (no turn will
//! carry it: the record of it stays in the stream).
//!
//! The same fold is the BUFFER of rule 6's turn feed (owner redesign
//! 2026-12-05): each `TurnQueued` and `MessagesJoined` is an unfed entry of its
//! run, in stream order. The `TurnFed` that says its messages were handed to
//! the child (recorded BEFORE the feed, rule 6) drops them from what the feed
//! reads, a partial feed's record dropping the prefix, and the rest is fed as
//! steers; they stay HANDED until the engine's own `TurnStartedRecorded` or
//! turn end names them (it took them: they are owed no more; a turn failed by
//! the loss of its host is no take, the sweep and a lapsed lease record it
//! for turns never taken too). A run that ENDS with entries unfed or handed
//! and not taken (a crash or a refusal between the record and the feed, or an
//! engine that exited holding the message) gives its messages back as pending,
//! for the session's next run to carry. [`Pending::unfed`] and
//! [`Pending::unfed_runs`] are what
//! the daemon feeds from; an entry whose `MessageSent` is not folded yet is
//! withheld, and so is every entry behind it (the feed's order is the
//! stream's).
//!
//! The streams are caught up one at a time, in no order across them (there is
//! no global position, S-d), so a run's `TurnQueued` may be folded before the
//! `MessageSent` it consumes: the consumed ids are kept per run, and a message
//! is pending when no run of its session consumed it, whichever came first.
//!
//! Nothing decides from it: the delivery policy reads what is pending to
//! choose what a `QueueTurn` carries, the feed reads what is unfed, and the
//! run's turn gate and the command ids (`send:<message_id>`,
//! `fed:<run>:<turn>:<first id>:<count>`) decide. `session show` lists what is
//! pending (D30).
//!
//! It is HELD in memory ([`catch_up`] is a `CatchUp::new`), rebuilt from each
//! stream's start by a process's first step, like `pending-launches`. On the
//! projector port it is a [`Held`] (S32): the same instance may also be
//! registered in the kernel, where a `HandleSync` naming `pending-messages`
//! is answered the stream's session as a `ctxloom.v1.Session` holding
//! its pending messages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::angzarr_router::hpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler};
use held_projection::{Fill, Held, Lock, Model};
use runs::{RunEvent, RUN_DOMAIN};
use sessions::{Delivery, SessionEvent, SessionRef, SESSION_DOMAIN};

/// A message sent a session that no turn has carried yet.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingMessage {
    pub message_id: String,
    pub delivery: Delivery,
    pub text: String,
    /// The session that sent it; `None`: the user.
    pub sender: Option<SessionRef>,
    /// The id of the message it answers.
    pub in_reply_to: Option<String>,
}

/// A turn recorded (`TurnQueued`, or a steer `MessagesJoined`) whose messages
/// no `TurnFed` has said were fed: what the daemon feeds a run's child, in
/// the order the run's stream recorded them. The messages are those the
/// session was sent, with their text.
#[derive(Clone, Debug, PartialEq)]
pub struct Unfed {
    /// The sequence of the page that recorded it: the turn number, as the
    /// fed record that drops it keys it.
    pub turn: u64,
    /// The messages still to feed, in order.
    pub messages: Vec<PendingMessage>,
    /// Every one is fed as a steer: the entry is a join, or the rest of a
    /// turn whose first message was fed already.
    pub steers: bool,
    /// The turn its messages go into: [`Unfed::turn`] for a turn queued, the
    /// turn joined (its `TurnQueued` page) for a join.
    pub into_turn: u64,
}

/// The ids of a turn (or a join) a run recorded and no fed record has
/// dropped, as the one-time migration scans them: no message resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffered {
    /// The sequence of the page that recorded it.
    pub turn: u64,
    pub message_ids: Vec<String>,
}

/// One session's messages, as its stream holds them.
#[derive(Default)]
struct Inbound {
    /// Every message sent it, in the order sent.
    sent: Vec<PendingMessage>,
    /// Closed: nothing it was sent is owed any more.
    closed: bool,
    /// The ids a primary's hook delivered (the terminal wake): carried by
    /// no run's turn, delivered all the same.
    delivered: BTreeSet<String>,
    /// The ids of `sent`, to tell a sent message from an unknown id.
    sent_ids: BTreeSet<String>,
    /// The ids sent and neither carried by a run nor delivered: what is
    /// pending while the session is open. Kept by the fold, so what is owed
    /// is read, not searched for.
    unsettled: BTreeSet<String>,
}

/// A turn (or a join) the run recorded and no fed record has dropped: the
/// ids still to feed.
struct Entry {
    /// The sequence of the page that recorded it.
    turn: u64,
    ids: Vec<String>,
    /// Every one is fed as a steer: a join, or the rest of a turn whose first
    /// message was fed already.
    steers: bool,
    /// The turn its messages go into: its own page, or the turn joined.
    into_turn: u64,
    /// A fed record named these ids already: handed, not taken.
    recorded: bool,
}

/// Drop `ids` from `entries`. An entry that loses some but not all of its
/// ids was fed from the front, so the rest are steers.
fn drop_ids(entries: &mut Vec<Entry>, ids: &[String]) {
    for entry in entries.iter_mut() {
        let before = entry.ids.len();
        entry.ids.retain(|id| !ids.contains(id));
        if entry.ids.len() < before {
            entry.steers = true;
        }
    }
    entries.retain(|entry| !entry.ids.is_empty());
}

/// What one run stream says: its session, the message ids its turns
/// carried, and which of them no fed record has dropped yet.
#[derive(Default)]
struct Carried {
    session: String,
    ids: BTreeSet<String>,
    unfed: Vec<Entry>,
    /// What a fed record dropped from `unfed` and the engine has not taken
    /// (no turn start or end names it): the record precedes the feed, so it
    /// says the daemon handed the message, not that the child has it. A run
    /// that ends with it gives it back.
    handed: Vec<Entry>,
    /// The run ended: what it never took is in `given_back`.
    ended: bool,
    /// The entries the run ended with, unfed: their messages are pending
    /// again for the session's next run, until a fed record (the run ended
    /// between the feed and its record) says they were fed.
    given_back: Vec<Entry>,
    /// The ids `ids` gained (`true`) or lost (`false`) since the fold last
    /// drained it: what keeps [`Pending::carrying`] right.
    delta: Vec<(String, bool)>,
}

impl Carried {
    fn carry(&mut self, id: String) {
        if self.ids.insert(id.clone()) {
            self.delta.push((id, true));
        }
    }

    /// Record `ids`, queued by the page at `turn` into turn `into_turn`, as
    /// carried and unfed.
    fn record(&mut self, turn: u64, ids: Vec<String>, steers: bool, into_turn: u64) {
        for id in &ids {
            self.carry(id.clone());
        }
        self.unfed.push(Entry {
            turn,
            ids,
            steers,
            into_turn,
            recorded: false,
        });
    }

    /// `ids` were taken (the engine's own start or end of them): they are
    /// owed no more.
    fn fed(&mut self, ids: &[String]) {
        drop_ids(&mut self.unfed, ids);
        drop_ids(&mut self.handed, ids);
    }

    /// A fed record, which states the past. While the run lives it moves
    /// `ids` from the buffer the feed reads to `handed`; after the run's end
    /// it takes the messages back from the next run's.
    fn recorded_fed(&mut self, ids: &[String]) {
        if self.ended {
            drop_ids(&mut self.given_back, ids);
            for id in ids {
                self.carry(id.clone());
            }
            return;
        }
        for entry in &mut self.unfed {
            let (moved, kept): (Vec<String>, Vec<String>) =
                entry.ids.drain(..).partition(|id| ids.contains(id));
            entry.ids = kept;
            if !moved.is_empty() {
                entry.steers = true;
                self.handed.push(Entry {
                    turn: entry.turn,
                    ids: moved,
                    steers: false,
                    into_turn: entry.into_turn,
                    recorded: true,
                });
            }
        }
        self.unfed.retain(|entry| !entry.ids.is_empty());
    }

    /// The run ended: what it never took is carried by none, so it is
    /// pending again for the session's next run.
    fn end(&mut self) {
        self.ended = true;
        let owed = std::mem::take(&mut self.handed)
            .into_iter()
            .chain(std::mem::take(&mut self.unfed));
        for entry in owed {
            for id in &entry.ids {
                if self.ids.remove(id) {
                    self.delta.push((id.clone(), false));
                }
            }
            self.given_back.push(entry);
        }
    }
}

/// The pending messages.
#[derive(Default)]
pub struct Pending {
    /// Each session's messages, by its id text.
    sessions: BTreeMap<String, Inbound>,
    /// Each run stream's carried ids, by its root.
    runs: BTreeMap<Vec<u8>, Carried>,
    /// How many runs carry each message id, by the session they name: what
    /// the fold keeps so that whether a message is carried is a lookup, not
    /// a scan of every run ever folded.
    carrying: BTreeMap<String, BTreeMap<String, usize>>,
    /// The runs with an entry unfed (a subset of `runs`).
    with_unfed: BTreeSet<Vec<u8>>,
    /// The sessions with something pending: open, and a message unsettled.
    owing: BTreeSet<String>,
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
        let domain = book.cover.as_ref().map_or("", |c| c.domain.as_str());
        let root = root_of(book);
        let session = text_of(&root);
        for (sequence, step) in steps(book) {
            match (domain, step) {
                (RUN_DOMAIN, Step::Closed) => self.drop_run(&root),
                (RUN_DOMAIN, Step::Event(event)) => {
                    self.fold_run(&root, sequence, RunEvent::from_any(event)?);
                }
                (SESSION_DOMAIN, Step::Closed) => {
                    self.sessions.remove(&session);
                    self.owing.remove(&session);
                }
                (SESSION_DOMAIN, Step::Event(event)) => {
                    self.fold_session(&session, SessionEvent::from_any(event)?);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fold_run(&mut self, root: &[u8], sequence: u64, event: RunEvent) {
        let relevant = matches!(
            event,
            RunEvent::RunEnqueued(_)
                | RunEvent::TurnQueued(_)
                | RunEvent::MessagesJoined(_)
                | RunEvent::TurnFed(_)
                | RunEvent::TurnStartedRecorded(_)
                | RunEvent::TurnCompletedRecorded(_)
                | RunEvent::TurnFailedRecorded(_)
                | RunEvent::TurnInterrupted(_)
                | RunEvent::RunEnded(_)
        );
        if !relevant {
            return;
        }
        let run = self.runs.entry(root.to_vec()).or_default();
        let session_before = run.session.clone();
        match event {
            RunEvent::RunEnqueued(enqueued) => run.session = enqueued.session,
            RunEvent::TurnQueued(queued) => {
                run.record(sequence, queued.message_ids, false, sequence);
            }
            // A steer taken into the turn in flight is carried by it, and fed
            // as a steer.
            RunEvent::MessagesJoined(joined) => {
                run.record(sequence, joined.message_ids, true, joined.turn);
            }
            RunEvent::TurnFed(fed) => run.recorded_fed(&fed.message_ids),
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
            RunEvent::RunEnded(_) => run.end(),
            _ => {}
        }
        let delta = std::mem::take(&mut run.delta);
        let session = run.session.clone();
        let moved: Vec<String> = if session == session_before {
            Vec::new()
        } else {
            run.ids.iter().cloned().collect()
        };
        if run.unfed.is_empty() {
            self.with_unfed.remove(root);
        } else {
            self.with_unfed.insert(root.to_vec());
        }
        for id in moved {
            self.uncarry(&session_before, &id);
            self.carry(&session, &id);
        }
        for (id, gained) in delta {
            if gained {
                self.carry(&session, &id);
            } else {
                self.uncarry(&session, &id);
            }
        }
    }

    /// A tombstoned run stream: what it carried is carried no more.
    fn drop_run(&mut self, root: &[u8]) {
        self.with_unfed.remove(root);
        if let Some(run) = self.runs.remove(root) {
            for id in &run.ids {
                self.uncarry(&run.session, id);
            }
        }
    }

    /// One more run of `session` carries `id`.
    fn carry(&mut self, session: &str, id: &str) {
        let count = self
            .carrying
            .entry(session.to_string())
            .or_default()
            .entry(id.to_string())
            .or_insert(0);
        *count += 1;
        if *count == 1 {
            if let Some(inbound) = self.sessions.get_mut(session) {
                inbound.unsettled.remove(id);
                self.refresh(session);
            }
        }
    }

    /// One run fewer of `session` carries `id`; with none left it is pending
    /// again, if it was sent and not delivered.
    fn uncarry(&mut self, session: &str, id: &str) {
        let Some(ids) = self.carrying.get_mut(session) else {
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
            self.carrying.remove(session);
        }
        if let Some(inbound) = self.sessions.get_mut(session) {
            if inbound.sent_ids.contains(id) && !inbound.delivered.contains(id) {
                inbound.unsettled.insert(id.to_string());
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

    fn fold_session(&mut self, session: &str, event: SessionEvent) {
        match event {
            SessionEvent::MessageSent(sent) => {
                let carried = self.carried(session, &sent.message_id);
                let inbound = self.sessions.entry(session.to_string()).or_default();
                inbound.sent_ids.insert(sent.message_id.clone());
                if !carried && !inbound.delivered.contains(&sent.message_id) {
                    inbound.unsettled.insert(sent.message_id.clone());
                }
                inbound.sent.push(PendingMessage {
                    message_id: sent.message_id,
                    delivery: sent.delivery,
                    text: sent.text,
                    sender: sent.sender,
                    in_reply_to: sent.in_reply_to,
                });
            }
            SessionEvent::SessionClosed(_) => {
                self.sessions.entry(session.to_string()).or_default().closed = true;
            }
            // An explicit resume reopened it: it takes work again, as the
            // aggregate folds it.
            SessionEvent::SessionReopened(_) => {
                self.sessions.entry(session.to_string()).or_default().closed = false;
            }
            SessionEvent::MessagesDelivered(delivered) => {
                let inbound = self.sessions.entry(session.to_string()).or_default();
                for id in &delivered.message_ids {
                    inbound.unsettled.remove(id);
                }
                inbound.delivered.extend(delivered.message_ids);
            }
            _ => return,
        }
        self.refresh(session);
    }

    /// Whether a run of `session` carried `message_id`.
    fn carried(&self, session: &str, message_id: &str) -> bool {
        self.carrying
            .get(session)
            .is_some_and(|ids| ids.contains_key(message_id))
    }

    /// Whether `session` (its id text) was ever sent the message
    /// `message_id`, whether a turn has carried it, it was delivered, or the
    /// session has closed since: what its stream holds, not what is owed.
    pub fn has_sent(&self, session: &str, message_id: &str) -> bool {
        self.sessions
            .get(session)
            .is_some_and(|inbound| inbound.sent.iter().any(|m| m.message_id == message_id))
    }

    /// The message `message_id` `session` (its id text) was sent, whether or
    /// not a turn has carried it.
    pub fn sent(&self, session: &str, message_id: &str) -> Option<&PendingMessage> {
        self.sessions
            .get(session)?
            .sent
            .iter()
            .find(|m| m.message_id == message_id)
    }

    /// The messages `session` (its id text) was sent and no turn has carried,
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
    /// What `run` (its root as text) recorded and no fed record dropped, in
    /// stream order, as far as every message of it is known: an entry whose
    /// `MessageSent` is not folded yet is withheld, and the entries behind it
    /// with it (the order is the feed's). Nothing once its session is closed.
    pub fn unfed(&self, run: &str) -> Vec<Unfed> {
        let Ok(root) = uuid::Uuid::parse_str(run) else {
            return Vec::new();
        };
        self.runs
            .get(root.as_bytes().as_slice())
            .map(|carried| self.unfed_of(carried))
            .unwrap_or_default()
    }

    /// Every run with something unfed, by its root as text.
    pub fn unfed_runs(&self) -> BTreeMap<String, Vec<Unfed>> {
        #[cfg(test)]
        self.work
            .fetch_add(self.with_unfed.len(), std::sync::atomic::Ordering::Relaxed);
        self.with_unfed
            .iter()
            .filter_map(|root| Some((root, self.runs.get(root)?)))
            .map(|(root, carried)| (text_of(root), self.unfed_of(carried)))
            .filter(|(_, unfed)| !unfed.is_empty())
            .collect()
    }

    /// Every run with an entry no fed record has dropped, live or ended (an
    /// ended run's are those it gave back), by its root as text: what the
    /// migration of the buffer records fed.
    pub fn buffered_runs(&self) -> BTreeMap<String, Vec<Buffered>> {
        self.runs
            .iter()
            .map(|(root, carried)| {
                let entries = carried
                    .unfed
                    .iter()
                    .chain(&carried.given_back)
                    .filter(|entry| !entry.recorded);
                let buffered = entries
                    .map(|entry| Buffered {
                        turn: entry.turn,
                        message_ids: entry.ids.clone(),
                    })
                    .collect::<Vec<_>>();
                (text_of(root), buffered)
            })
            .filter(|(_, buffered)| !buffered.is_empty())
            .collect()
    }

    fn unfed_of(&self, carried: &Carried) -> Vec<Unfed> {
        let Some(inbound) = self
            .sessions
            .get(&carried.session)
            .filter(|inbound| !inbound.closed)
        else {
            return Vec::new();
        };
        let mut unfed = Vec::new();
        for entry in &carried.unfed {
            let messages: Option<Vec<PendingMessage>> = entry
                .ids
                .iter()
                .map(|id| {
                    inbound
                        .sent
                        .iter()
                        .find(|sent| &sent.message_id == id)
                        .cloned()
                })
                .collect();
            let Some(messages) = messages else {
                break;
            };
            unfed.push(Unfed {
                turn: entry.turn,
                messages,
                steers: entry.steers,
                into_turn: entry.into_turn,
            });
        }
        unfed
    }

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

/// The steps of `book`, each with the sequence of its page; a framework meta
/// page is no domain's event.
fn steps(book: &EventBook) -> impl Iterator<Item = (u64, Step<'_>)> {
    book.pages.iter().filter_map(|page| {
        if tombstone::is(page) {
            return Some((page.sequence, Step::Closed));
        }
        match &page.body {
            Some(event_page::Body::Event(event)) => Some((page.sequence, Step::Event(event))),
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
    let session = match cover.domain.as_str() {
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
}

/// An empty model on the projector port, held in memory, to catch up from a
/// store.
pub fn catch_up() -> CatchUp<PendingMessages> {
    caught_up(PendingMessages::default())
}

/// `model` caught up from a store: its catch-up, sharing its fold (S32).
pub fn caught_up(model: PendingMessages) -> CatchUp<PendingMessages> {
    CatchUp::new(&SOURCES, model).expect("the pending messages read the session and run domains")
}

/// The domains the model folds.
pub const SOURCES: [&str; 2] = [SESSION_DOMAIN, RUN_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
