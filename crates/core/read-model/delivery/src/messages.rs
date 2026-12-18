//! The messages half of the delivery model: what each session was sent and what has settled it
//! (D28 K3), folded from the session and run streams by [`crate::Deliveries`].
//!
//! A message is PENDING from its `MessageSent` on the recipient session until
//! a run of the session records it fed: a `TurnFed` naming it (recorded BEFORE
//! the hand to the engine, rule 6), or the engine's own start, end or cut of a
//! turn naming it. Being carried by a queued turn, of whatever kind, is not enough: a terminal turn no client feeds stays pending, and so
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

use std::collections::{BTreeMap, BTreeSet};

use angzarr_embedded::v1::{Cover, EventBook};
use angzarr_embedded::Any;
use projection_ports::{Doc, Op, ProjectionError};
use runs::{RunEvent, RUN_DOMAIN};
use sessions::{Delivery, SessionEvent, SessionRef, SESSION_DOMAIN};

use crate::messages_stored as stored;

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
pub(crate) struct Inbound {
    /// Every message sent it, in the order sent.
    pub(crate) sent: Vec<PendingMessage>,
    /// Closed: nothing it was sent is owed any more.
    pub(crate) closed: bool,
    /// The ids of `sent`, to tell a sent message from an unknown id.
    pub(crate) sent_ids: BTreeSet<String>,
    /// The ids sent and not fed by a run: what is
    /// pending while the session is open. Kept by the fold, so what is owed
    /// is read, not searched for.
    pub(crate) unsettled: BTreeSet<String>,
    /// The positions in `sent` of each message id.
    pub(crate) ords: BTreeMap<String, Vec<usize>>,
}

/// What changed since the projection was last written.
#[derive(Default)]
pub(crate) struct Dirty {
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
pub(crate) struct Carried {
    pub(crate) session: String,
    pub(crate) ids: BTreeSet<String>,
    /// The run ended: it feeds no more.
    pub(crate) ended: bool,
    /// The ids `ids` gained (`true`) or lost (`false`) since the fold last
    /// drained it: what keeps [`Pending::fed_by`] right.
    pub(crate) delta: Vec<(String, bool)>,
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
pub(crate) struct Pending {
    /// Each session's messages, by its id text.
    pub(crate) sessions: BTreeMap<String, Inbound>,
    /// Each run stream's fed ids, by its root.
    pub(crate) runs: BTreeMap<Vec<u8>, Carried>,
    /// How many runs fed each message id, by the session they name: what
    /// the fold keeps so that whether a message is fed is a lookup, not
    /// a scan of every run ever folded.
    pub(crate) fed_by: BTreeMap<String, BTreeMap<String, usize>>,
    /// The sessions with something pending: open, and a message unsettled.
    pub(crate) owing: BTreeSet<String>,
    /// What changed since the last commit to the projection.
    pub(crate) dirty: Dirty,
    /// How many messages the ledger has taken: moves when a text becomes readable.
    pub(crate) taken: u64,
    /// Units of read work done (sessions visited, runs examined): the seam
    /// the cost tests count.
    #[cfg(test)]
    pub(crate) work: std::sync::atomic::AtomicUsize,
}

pub(crate) fn root_of(book: &EventBook) -> Vec<u8> {
    book.cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .map(|root| root.value.to_vec())
        .unwrap_or_default()
}

/// A stream root as the text a run names its session by.
pub(crate) fn text_of(root: &[u8]) -> String {
    uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

impl Pending {
    /// A tombstoned session stream: what the model held of it leaves, and what follows
    /// starts afresh.
    pub(crate) fn close_session(&mut self, session: &str) {
        self.sessions.remove(session);
        self.owing.remove(session);
        self.dirty.messages.retain(|(of, _)| of != session);
        self.dirty.sessions.remove(session);
        self.dirty.dropped.insert(session.to_string());
    }

    pub(crate) fn fold_run(&mut self, root: &[u8], event: &RunEvent) {
        let relevant = matches!(
            *event,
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
            RunEvent::RunEnqueued(enqueued) => run.session = enqueued.session.clone(),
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
    pub(crate) fn drop_run(&mut self, root: &[u8]) {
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
        self.taken += 1;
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

    pub(crate) fn fold_session(&mut self, session: &str, event: SessionEvent) {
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
    /// messages (a test's whole-model read).
    #[cfg(test)]
    pub fn owed(&self) -> Vec<(String, Vec<PendingMessage>)> {
        self.owing
            .iter()
            .map(|session| (session.clone(), self.pending(session)))
            .collect()
    }
}

impl Pending {
    pub(crate) fn row_changes(&self) -> Vec<Op> {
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

    pub(crate) fn rows_saved(&mut self) {
        self.dirty = Dirty::default();
    }

    pub(crate) fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        let (sessions, runs) = stored::restore(docs)?;
        self.sessions = sessions;
        self.runs = runs;
        for run in self.runs.values() {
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

    /// The session `cover` names, or its run's session, as the resource holding its pending
    /// messages.
    pub(crate) fn view(&self, cover: &Cover) -> Option<Any> {
        view_of(self, cover)
    }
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

#[cfg(test)]
#[path = "messages.test.rs"]
mod tests;
