//! The turn feed (rule 6; owner redesign 2026-12-05): what reaches a hosted
//! child's LLM as a turn, and the record that it did.
//!
//! A turn is two records and a feed. `QueueTurn` records the turn
//! (`TurnQueued`, or `MessagesJoined` for a steer taken into the turn in
//! flight); the feed puts its messages into the child's conversation; and
//! `RecordTurnFed` records that it did (`TurnFed`), which drops the turn from
//! the buffer the pending-messages model keeps of recorded, unfed turns.
//! RECORD FED, THEN FEED, one message at a time (rule 6: record, then hand):
//! a crash between the two loses that message to the child, never feeds it
//! twice, so the child's LLM takes a message at most once. A send the child
//! refuses leaves its record where it is, and the daemon keeps the message
//! owed to send again ([`Daemon::feed_owed`]), for the buffer has dropped it.
//! A message recorded fed and not taken by the engine (it refused it, or only
//! held it and exited) is given back to the session's next run when its run
//! ends, a fresh conversation to which it is a new delivery. A child under a runner is the exception: its runner records what its engine
//! takes, before it tells the engine, so the daemon records none for it.
//!
//! - [`Daemon::feed`] takes a run's buffered entries in the order the run
//!   recorded them. The entry exists only because its turn was recorded,
//!   which is the proof, and [`Recorded::pending`] is the token that proof
//!   makes: this module is the one place that may call it (a lint,
//!   `just lint-feed-pending`, refuses it anywhere else, tests included).
//! - [`Daemon::deliver`] records the turn a plan gives a session and hands
//!   the child its messages in the same step, from the answer that recorded
//!   it ([`Recorded::answered`]); a DUPLICATE answer feeds nothing now, for
//!   the turn was recorded by an earlier attempt and the buffer feeds it.
//!
//! An entry is fed message by message, the first with its turn's delivery and
//! the rest as steers (a join is all steers). Each message has a fed record
//! of its own (`runs::turn_fed_key`). A send the child refuses hands its token
//! back ([`Unsent`]): that message is owed. A message
//! the engine only holds ([`Queued::Held`]) is recorded like one it wrote, and
//! is not sent again.

use std::collections::BTreeSet;

use agent_feed_port::{
    Cause, ChildMessage, Gate, MessageDelivery, Queued, Queueing, Recorded, Unsent,
};
use angzarr_embedded::v1::{event_page, DeliveryOutcome, EventBook};
use angzarr_embedded::{Failure, Payload};
use pending_messages::{PendingMessage, Unfed};
use run_ports::Edge;
use runs::RunEvent;
use runs_application::turn_fed_book;
use session_policies::{fed_key, RunAt, Sent};

use crate::daemon::{child_delivery, Hosted, Taken};
use crate::Daemon;

/// Where the right to feed a message comes from.
#[derive(Clone, Copy)]
enum Right {
    /// The entry is the buffer's: its turn was recorded and no fed record
    /// has dropped it.
    Buffered,
    /// The turn was recorded by the answer in hand, first recording.
    Answered,
}

impl Right {
    /// The token for one message of the entry; none where the answer was no
    /// first recording.
    fn token(self) -> Option<Recorded> {
        match self {
            Right::Buffered => Some(Recorded::pending()),
            Right::Answered => Recorded::answered(Gate::TurnQueued, DeliveryOutcome::Applied),
        }
    }
}

/// Hand `entry`'s messages to `hosted`'s child, from the front, a runner's
/// child that records them itself. The first has its turn's delivery unless
/// the entry is a join or the rest of a turn (its first was fed already); the
/// others are steers. A message the engine only held is taken but not fed: it
/// is noted held and not sent again.
fn hand_to_runner(hosted: &mut Hosted, entry: &Unfed, right: Right) -> usize {
    for (at, message) in entry.messages.iter().enumerate() {
        if hosted.held.contains_key(&message.message_id) {
            continue;
        }
        let Some(token) = right.token() else {
            return at;
        };
        let sent = send_one(hosted, entry, at, token);
        match sent {
            Err(_) => return at,
            Ok(_) => {
                hosted
                    .held
                    .insert(message.message_id.clone(), fed_key(&hosted.at, entry));
            }
        }
    }
    entry.messages.len()
}

/// Send the message `at` of `entry` to `hosted`'s child.
fn send_one(hosted: &Hosted, entry: &Unfed, at: usize, token: Recorded) -> Result<Queued, Unsent> {
    let message = &entry.messages[at];
    let delivery = match (at, entry.steers) {
        (0, false) => child_delivery(message.delivery),
        _ => MessageDelivery::Steer,
    };
    let queueing = Queueing {
        cause: Cause::on(runs::RUN_DOMAIN, &hosted.at.run(), entry.turn),
        turn: entry.into_turn,
    };
    hosted.control.send(
        token,
        &queueing,
        ChildMessage::new(message.message_id.clone(), message.text.clone()),
        delivery,
    )
}

/// The page, in `books`, that recorded the turn the delivery queued: its
/// sequence, and for a steer taken into the turn in flight, the turn it
/// joined.
fn queued_page<'a>(books: impl IntoIterator<Item = &'a EventBook>) -> Option<(u64, Option<u64>)> {
    books
        .into_iter()
        .flat_map(|book| book.pages.iter())
        .find_map(|page| {
            let Some(event_page::Body::Event(any)) = &page.body else {
                return None;
            };
            match RunEvent::from_any(any).ok()? {
                RunEvent::TurnQueued(_) => Some((page.sequence, None)),
                RunEvent::MessagesJoined(joined) => Some((page.sequence, Some(joined.turn))),
                _ => None,
            }
        })
}

impl<E: Edge + 'static> Daemon<E> {
    /// Hand `at`'s child what its run recorded and no fed record has dropped,
    /// in the order recorded, and record each entry fed (the whole of it, or
    /// the prefix the child took). Done when every entry was fed; else again
    /// next round, from where it stopped.
    pub(crate) async fn feed(&mut self, at: &RunAt, entries: &[Unfed]) -> Taken {
        // What the child refused is sent first: no entry overtakes it.
        if self
            .hosted
            .get(&at.run())
            .is_some_and(|hosted| !hosted.owed.is_empty())
        {
            return Taken::Again;
        }
        for entry in entries {
            if !self.hand_entry(at, entry, Right::Buffered).await {
                return Taken::Again;
            }
        }
        Taken::Done
    }

    /// Record the turn `queue` queues for `messages` and hand them to `at`'s
    /// child, once. The coordinator's answer to the `QueueTurn` is the token:
    /// a DUPLICATE (queued by an earlier attempt) feeds nothing, the buffer
    /// feeds it; a committed turn whose answer carried no page (a failed
    /// projector or policy step after the commit) is the buffer's likewise.
    pub(crate) async fn deliver(
        &mut self,
        at: &RunAt,
        queue: &Sent,
        messages: &[PendingMessage],
    ) -> Taken {
        if !self.hosted.contains_key(&at.run()) {
            return Taken::Again;
        }
        let queued = match self.edge.handle(queue.book.clone()).await {
            Ok(answered) => match answered.delivery {
                DeliveryOutcome::Applied => answered
                    .events
                    .as_ref()
                    .and_then(|events| queued_page(std::iter::once(events))),
                _ => None,
            },
            Err(Failure::Rejected(rejected)) => {
                (self.say)(&format!("{} refused: {}", queue.key, rejected.report()));
                return Taken::Refused;
            }
            Err(Failure::Projection { committed, .. }) => {
                let run = runs::run_root(&at.session, at.incarnation);
                queued_page(committed.iter().filter(|book| {
                    book.cover.as_ref().and_then(|cover| cover.root.as_ref()) == Some(&run)
                }))
            }
            // The chain committed past the turn's own record: the buffer
            // holds the turn, and feeds it.
            Err(Failure::Downstream { .. }) => None,
            Err(other) => {
                if self.complained.insert(queue.key.clone()) {
                    (self.say)(&format!("{} failed: {other:?}", queue.key));
                }
                return Taken::Again;
            }
        };
        if let Some((turn, joined)) = queued {
            let entry = Unfed {
                turn,
                messages: messages.to_vec(),
                steers: joined.is_some(),
                into_turn: joined.unwrap_or(turn),
            };
            self.hand_entry(at, &entry, Right::Answered).await;
        }
        Taken::Done
    }

    /// Hand one entry to `at`'s child. Whether the whole of it was handed.
    async fn hand_entry(&mut self, at: &RunAt, entry: &Unfed, right: Right) -> bool {
        let run = at.run();
        let Some(hosted) = self.hosted.get_mut(&run) else {
            return false;
        };
        if hosted.runner {
            if hand_to_runner(hosted, entry, right) < entry.messages.len() {
                return false;
            }
        } else if !Box::pin(self.hand_recording(at, entry, right)).await {
            return false;
        }
        self.done.insert(fed_key(at, entry));
        true
    }

    /// Hand the messages of `entry` to a child the daemon hosts, each
    /// recorded fed BEFORE the child is sent it (rule 6: record, then hand).
    /// A send the child refuses leaves its record where it is and owes that
    /// message to a later round, for the buffer has dropped it; the messages
    /// behind it are unrecorded, and wait in the buffer behind it. A record that fails is not owed: nothing was recorded,
    /// and the buffer feeds it again.
    async fn hand_recording(&mut self, at: &RunAt, entry: &Unfed, right: Right) -> bool {
        let run = at.run();
        for (index, message) in entry.messages.iter().enumerate() {
            let Some(hosted) = self.hosted.get(&run) else {
                return false;
            };
            if hosted.held.contains_key(&message.message_id) {
                continue;
            }
            let Some(token) = right.token() else {
                return false;
            };
            let ids = [message.message_id.clone()];
            let book = turn_fed_book(
                &runs::run_root(&at.session, at.incarnation),
                entry.turn,
                &ids,
            );
            match self.edge.handle(book).await {
                Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => {}
                Err(other) => {
                    let key = fed_key(at, entry);
                    if self.complained.insert(key.clone()) {
                        (self.say)(&format!("{key} failed: {other:?}"));
                    }
                    return false;
                }
            }
            let Some(hosted) = self.hosted.get_mut(&run) else {
                return false;
            };
            let sent = send_one(hosted, entry, index, token);
            match sent {
                Err(_) => {
                    let rest = Unfed {
                        turn: entry.turn,
                        messages: vec![entry.messages[index].clone()],
                        steers: entry.steers || index > 0,
                        into_turn: entry.into_turn,
                    };
                    if let Some(hosted) = self.hosted.get_mut(&run) {
                        hosted.owed.push(rest);
                    }
                    // Boxed: the round's future must not outgrow a default thread stack.
                    Box::pin(self.record_unhanded(at, entry.turn, &ids)).await;
                    return false;
                }
                Ok(Queued::Held) => {
                    if let Some(hosted) = self.hosted.get_mut(&run) {
                        hosted
                            .held
                            .insert(message.message_id.clone(), fed_key(at, entry));
                    }
                    // Boxed: the round's future must not outgrow a default thread stack.
                    Box::pin(self.record_unhanded(at, entry.turn, &ids)).await;
                }
                Ok(_) => {}
            }
        }
        true
    }

    /// Record that `ids`, recorded fed before the send, were not handed to
    /// the child (it refused them, or only held them): they stay owed to the
    /// run's end as a new delivery, which a fed record would have consumed.
    async fn record_unhanded(&mut self, at: &RunAt, turn: u64, ids: &[String]) {
        let book = runs_application::feed_refused_book(
            &runs::run_root(&at.session, at.incarnation),
            turn,
            ids,
            0,
        );
        if let Err(other) = self.edge.handle(book).await {
            if !matches!(
                other,
                Failure::Projection { .. } | Failure::Downstream { .. }
            ) {
                (self.say)(&format!("unhanded record failed: {other:?}"));
            }
        }
    }

    /// Record that `ids`, recorded unhanded, were handed after all.
    async fn record_rehanded(&mut self, at: &RunAt, turn: u64, ids: &[String]) {
        let book = runs_application::turn_refed_book(
            &runs::run_root(&at.session, at.incarnation),
            turn,
            ids,
        );
        if let Err(other) = self.edge.handle(book).await {
            if !matches!(
                other,
                Failure::Projection { .. } | Failure::Downstream { .. }
            ) {
                (self.say)(&format!("rehanded record failed: {other:?}"));
            }
        }
    }

    /// Send what a refused send left owed, each run's entries in the order
    /// they were owed, and stop a run's at the first the child refuses again.
    /// The runs still owing, so no later turn overtakes them.
    pub(crate) async fn feed_owed(&mut self) -> BTreeSet<String> {
        let mut owing = BTreeSet::new();
        let runs: Vec<String> = self
            .hosted
            .iter()
            .filter(|(_, hosted)| !hosted.owed.is_empty())
            .map(|(run, _)| run.clone())
            .collect();
        for run in runs {
            let Some(hosted) = self.hosted.get_mut(&run) else {
                continue;
            };
            let at = hosted.at.clone();
            for entry in std::mem::take(&mut hosted.owed) {
                if !Box::pin(self.hand_sent(&at, &entry)).await {
                    owing.insert(run.clone());
                }
            }
        }
        owing
    }

    /// Hand an owed `entry`: its messages were recorded already, so each is
    /// only sent. The rest of it is owed again at the first the child
    /// refuses.
    async fn hand_sent(&mut self, at: &RunAt, entry: &Unfed) -> bool {
        for index in 0..entry.messages.len() {
            let id = entry.messages[index].message_id.clone();
            let Some(hosted) = self.hosted.get_mut(&at.run()) else {
                return false;
            };
            if hosted.held.contains_key(&id) {
                continue;
            }
            // Its turn and its messages' fed records were recorded: the proof.
            match send_one(hosted, entry, index, Recorded::pending()) {
                Err(_) => {
                    hosted.owed.push(Unfed {
                        turn: entry.turn,
                        messages: vec![entry.messages[index].clone()],
                        steers: entry.steers || index > 0,
                        into_turn: entry.into_turn,
                    });
                    return false;
                }
                Ok(Queued::Held) => {
                    hosted.held.insert(id, fed_key(at, entry));
                }
                // Taken after a refusal: it was recorded unhanded, so it is
                // recorded handed again.
                Ok(_) => {
                    Box::pin(self.record_rehanded(at, entry.turn, &[id])).await;
                }
            }
        }
        true
    }
}
