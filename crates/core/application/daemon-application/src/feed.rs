//! The turn feed (rule 6; owner redesign 2026-12-05): what reaches a hosted
//! child's LLM as a turn, and the record that it did.
//!
//! A turn is two records and a feed. `QueueTurn` records the turn
//! (`TurnQueued`, or `MessagesJoined` for a steer taken into the turn in
//! flight); the feed puts its messages into the child's conversation; and
//! `RecordTurnFed` records that it did (`TurnFed`), which drops the turn from
//! the buffer the pending-messages model keeps of recorded, unfed turns. FEED,
//! THEN RECORD FED: a crash between the two feeds the turn once more, usually
//! to a new incarnation that never saw it (rule 6: at most once more after a
//! crash between feed and record), and a turn nothing fed is never lost, for
//! its entry stays in the buffer until a fed record drops it.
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
//! the rest as steers (a join is all steers). A send the child refuses hands
//! its token back ([`Unsent`]): the messages fed so far are recorded fed, as
//! a range of their own (`runs::turn_fed_key`), and the rest stays buffered
//! for the next round. A conversation that already took an id answers
//! [`Queued::Already`], which counts as fed. A message the engine only holds
//! ([`Queued::Held`]) is not fed: it earns no fed record, and the engine's
//! own turn start records it fed; an engine that exits holding it leaves it
//! in the buffer, and the run's end gives it back to the next run.

use agent_feed_port::{
    Cause, ChildMessage, Gate, MessageDelivery, Queued, Queueing, Recorded, Unsent,
};
use angzarr_embedded::v1::{event_page, Cover, DeliveryOutcome, EventBook, Uuid};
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

/// What `hosted`'s child did with an entry's messages.
struct Handed {
    /// How many of them, from the front, it took: written, or held.
    taken: usize,
    /// The ids it wrote: fed.
    written: Vec<String>,
}

/// Hand `entry`'s messages to `hosted`'s child, from the front. The first has
/// its turn's delivery unless the entry is a join or the rest of a turn (its
/// first was fed already); the others are steers. A message the engine only
/// held is taken but not fed: it is noted held, not sent again, and left
/// unrecorded so an engine that exits with it gives it back.
fn hand(hosted: &mut Hosted, entry: &Unfed, right: Right) -> Handed {
    let mut written = Vec::new();
    for (at, message) in entry.messages.iter().enumerate() {
        if hosted.held.contains_key(&message.message_id) {
            continue;
        }
        let delivery = match (at, entry.steers) {
            (0, false) => child_delivery(message.delivery),
            _ => MessageDelivery::Steer,
        };
        let Some(token) = right.token() else {
            return Handed { taken: at, written };
        };
        let queueing = Queueing {
            cause: Cause::on(runs::RUN_DOMAIN, &hosted.at.run(), entry.turn),
            turn: entry.into_turn,
        };
        let sent: Result<Queued, Unsent> = hosted.control.send(
            token,
            &queueing,
            ChildMessage::new(message.message_id.clone(), message.text.clone()),
            delivery,
        );
        match sent {
            Err(_) => return Handed { taken: at, written },
            Ok(Queued::Held) => {
                hosted
                    .held
                    .insert(message.message_id.clone(), fed_key(&hosted.at, entry));
            }
            Ok(_) => written.push(message.message_id.clone()),
        }
    }
    Handed {
        taken: entry.messages.len(),
        written,
    }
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

    /// Hand one entry and record what the child took. Whether the whole of
    /// it was fed and recorded.
    async fn hand_entry(&mut self, at: &RunAt, entry: &Unfed, right: Right) -> bool {
        let run = at.run();
        let Some(hosted) = self.hosted.get_mut(&run) else {
            return false;
        };
        let handed = hand(hosted, entry, right);
        if !handed.written.is_empty() {
            let ids = handed.written;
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
        }
        if handed.taken < entry.messages.len() {
            return false;
        }
        self.done.insert(fed_key(at, entry));
        true
    }
}

impl<E: Edge + 'static> Daemon<E> {
    /// The one-time migration of the turn feed's buffer (owner ruling
    /// 2026-12-05), at the start, after the read models caught up and before
    /// the sweep and the first plan round.
    ///
    /// Every turn the store recorded before the buffer existed and no fed
    /// record names would look owed to it (and an ended run's would be given
    /// to the child's next run), though the daemon that recorded it fed it or
    /// lost it for good. So each entry the buffer holds, of a live run or of
    /// an ended one, is recorded fed (`TurnFed`, keyed
    /// `fed:<run>:<turn>:<first id>:<count>`: a rerun answers DUPLICATE), and
    /// only then is the migration's marker recorded
    /// (`store_migrations::FEED_BUFFER_MIGRATION`). A start that finds the
    /// marker does nothing, so a turn recorded after it and never fed (a
    /// crash) stays owed. The marker is read as the stream itself, through
    /// the edge's read of a stream: present, the migration was applied; the
    /// write side reads no projection for it.
    pub(crate) async fn migrate_feed_buffer(&mut self) -> Result<(), String> {
        let name = store_migrations::FEED_BUFFER_MIGRATION;
        let cover = Cover {
            domain: store_migrations::STORE_MIGRATION_DOMAIN.to_string(),
            root: Some(store_migrations::store_migration_root(name)),
            edition: None,
        };
        let marker = self
            .edge
            .events(&cover, 0)
            .await
            .map_err(|e| format!("the {name} migration's marker is unreadable: {e:?}"))?;
        if !marker.is_empty() {
            return Ok(());
        }
        let buffered = self.pending.projector().pending().buffered_runs();
        for (run, entries) in buffered {
            let Ok(root) = uuid::Uuid::parse_str(&run) else {
                continue;
            };
            let root = Uuid::from_bytes(*root.as_bytes());
            for entry in entries {
                let book = turn_fed_book(&root, entry.turn, &entry.message_ids);
                match self.edge.handle(book).await {
                    Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => {}
                    Err(other) => {
                        return Err(format!("the {name} migration, {run}: {other:?}"));
                    }
                }
            }
        }
        let applied = store_migrations::RecordMigrationApplied {
            name: name.to_string(),
        };
        let key = store_migrations::store_migration_key(name);
        match self
            .edge
            .handle(sessions::fact_book(cover, &applied, &key))
            .await
        {
            Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => Ok(()),
            Err(other) => Err(format!("the {name} migration's marker: {other:?}")),
        }
    }
}
