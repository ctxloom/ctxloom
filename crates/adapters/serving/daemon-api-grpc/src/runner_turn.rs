//! The daemon's side of the runner protocol's Turn stream (design 3.3): one
//! per turn of a driven session, dialled by the runner when the control
//! stream says `TurnReady`.
//!
//! The registry holds a turn's feeds until its runner opens the turn, then
//! sends them down the Turn stream and the turn's later feeds after them.
//! What the runner's engine would not take comes back up as `Refused`, and
//! is GIVEN BACK: the daemon, whose plan it is, sends it again. So is
//! whatever the registry cannot vouch was fed: a feed sent down a stream that
//! ended before the runner answered it, and a feed still waiting when its
//! runner detached. A resend of a message the engine did take is answered
//! `Already` by its conversation, so nothing reaches the LLM twice. The
//! durable record of a feed is the runner's `TurnFed`, never this.

use std::collections::{BTreeMap, BTreeSet};

use angzarr_coordinator::angzarr_proto::v1::{command_page, CommandBook, Uuid};
use angzarr_coordinator::Credential;
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{
    attach_response, turn_request, turn_response, Cause, Feed, OwnStream, Queued, RecordRequest,
    TurnReady, TurnRef, TurnRequest, TurnResponse,
};
use tokio::sync::mpsc;
use tonic::Streaming;

use super::{Feeding, Registry, RunnerWrites, Table, Unsent, TURN_BACKLOG};
use daemon_api::{Backlogged, Due, NotAttached};

/// One turn of one run, as the registry holds it.
#[derive(Default)]
struct Turn {
    /// Feeds waiting for the runner to open the turn.
    waiting: Vec<Feed>,
    /// Ids sent down the open stream the runner has not answered.
    unanswered: BTreeSet<String>,
    /// The open stream, and the epoch of the open that holds it.
    stream: Option<(u64, mpsc::Sender<TurnResponse>)>,
}

impl Turn {
    fn idle(&self) -> bool {
        self.waiting.is_empty() && self.unanswered.is_empty() && self.stream.is_none()
    }
}

/// The turns of the attached runners, and what is given back, by run.
#[derive(Default)]
pub(super) struct Turns {
    next_epoch: u64,
    /// By run and turn (the `TurnRef`'s two texts).
    open: BTreeMap<(String, String), Turn>,
    given_back: BTreeMap<String, Vec<String>>,
}

impl Turns {
    fn give_back(&mut self, run: &str, ids: impl IntoIterator<Item = String>) {
        self.given_back
            .entry(run.to_string())
            .or_default()
            .extend(ids);
    }

    /// The runner of `run` detached: every feed still waiting for it is
    /// given back.
    pub(super) fn detached(&mut self, run: &str) {
        let mut back = Vec::new();
        for ((of, _), turn) in &mut self.open {
            if of == run {
                back.extend(turn.waiting.drain(..).map(|feed| feed.message_id));
            }
        }
        self.open.retain(|_, turn| !turn.idle());
        if !back.is_empty() {
            self.give_back(run, back);
        }
    }
}

fn wrapped(feed: Feed) -> TurnResponse {
    TurnResponse {
        kind: Some(turn_response::Kind::Feed(feed)),
    }
}

impl Registry {
    /// Feed `feed` to turn `turn` of the runner of `run`: down the turn's open
    /// stream, else held until the runner opens it, the first held announced
    /// with `TurnReady` down the control stream. Never waits: a runner that is
    /// not attached, or has not opened or read its turn, is refused and the
    /// daemon keeps the message.
    pub fn feed(&self, run: &str, turn: &str, feed: Feed) -> Result<(), Unsent> {
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        if !table.runs.contains_key(run) {
            return Err(Unsent::NotAttached(NotAttached {
                run: run.to_string(),
            }));
        }
        let backlogged = || {
            Unsent::Backlogged(Backlogged {
                run: run.to_string(),
            })
        };
        let key = (run.to_string(), turn.to_string());
        let entry = table.turns.open.entry(key.clone()).or_default();
        if let Some((_, sender)) = &entry.stream {
            let id = feed.message_id.clone();
            match sender.try_send(wrapped(feed.clone())) {
                Ok(()) => {
                    entry.unanswered.insert(id);
                    return Ok(());
                }
                Err(mpsc::error::TrySendError::Full(_)) => return Err(backlogged()),
                Err(mpsc::error::TrySendError::Closed(_)) => entry.stream = None,
            }
        }
        if entry.waiting.len() >= TURN_BACKLOG {
            return Err(backlogged());
        }
        let announce = entry.waiting.is_empty();
        entry.waiting.push(feed);
        if announce {
            let ready = attach_response::Kind::TurnReady(TurnReady {
                turn: Some(TurnRef {
                    run: run.to_string(),
                    turn: turn.to_string(),
                }),
            });
            if let Err(unsent) = table.send_down(run, ready) {
                if let Some(entry) = table.turns.open.get_mut(&key) {
                    entry.waiting.pop();
                }
                table.turns.open.retain(|_, turn| !turn.idle());
                return Err(unsent);
            }
        }
        Ok(())
    }

    /// The ids given back for `run` since last asked, each once: refused by
    /// its runner's engine, or not vouched fed.
    pub fn refused(&self, run: &str) -> Vec<String> {
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.turns.given_back.remove(run).unwrap_or_default()
    }

    /// The runner of `run` opened turn `turn`: what waits for it is sent
    /// down, and the stream holds the turn's later feeds. The receiver is
    /// what the Turn stream reads.
    pub(super) fn opened(&self, run: &str, turn: &str) -> (u64, mpsc::Receiver<TurnResponse>) {
        let (sender, receiver) = mpsc::channel(TURN_BACKLOG);
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.turns.next_epoch += 1;
        let epoch = table.turns.next_epoch;
        let entry = table
            .turns
            .open
            .entry((run.to_string(), turn.to_string()))
            .or_default();
        // The channel holds a whole backlog: what waits fits.
        for feed in entry.waiting.drain(..) {
            entry.unanswered.insert(feed.message_id.clone());
            let _ = sender.try_send(wrapped(feed));
        }
        entry.stream = Some((epoch, sender));
        (epoch, receiver)
    }

    /// Read the runner's answers up turn `turn`'s stream until it ends; then
    /// give back what it left unanswered, unless a later open of the turn
    /// holds it.
    pub(super) async fn answered(
        &self,
        run: &str,
        turn: &str,
        epoch: u64,
        mut incoming: Streaming<TurnRequest>,
    ) {
        let key = (run.to_string(), turn.to_string());
        while let Ok(Some(message)) = incoming.message().await {
            let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
            match message.kind {
                Some(turn_request::Kind::Took(took)) => {
                    if let Some(entry) = table.turns.open.get_mut(&key) {
                        entry.unanswered.remove(&took.message_id);
                    }
                }
                Some(turn_request::Kind::Refused(refused)) => {
                    if let Some(entry) = table.turns.open.get_mut(&key) {
                        entry.unanswered.remove(&refused.message_id);
                    }
                    table.turns.give_back(run, [refused.message_id]);
                    self.told_given_back();
                }
                Some(turn_request::Kind::Closing(_)) => break,
                // Live output has no watcher yet, and a second Open says
                // nothing new.
                Some(turn_request::Kind::Output(_) | turn_request::Kind::Open(_)) | None => {}
            }
        }
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        ended(&mut table, run, &key, epoch);
        drop(table);
        self.told_given_back();
    }

    /// Wake whoever waits on what is given back: the tests.
    pub(super) fn told_given_back(&self) {
        #[cfg(test)]
        self.given_back.notify_waiters();
    }
}

/// The Turn stream of a terminal run's turn `turn` (the sequence of the
/// `TurnQueued` that owes it), served from the run feed: each message the
/// turn names, whose text is known, is fed down it with that sequence. What
/// the client took is recorded fed (`RecordTurnFed`) once every message is
/// answered, or when its stream ends; the record is keyed by the run, the
/// sequence and the messages (`runs::turn_fed_key`), so the same turn
/// answered again, as a client that re-attaches does, is a DUPLICATE and
/// changes nothing. A turn that is no longer owed answers an empty stream.
/// What the client refuses is recorded refused (`RecordFeedRefused`), and the
/// feed owes those messages again as a turn of their own; the fed record
/// covers only what was taken.
pub(super) async fn fed_from_feed(
    feeding: &Feeding,
    writes: std::sync::Arc<dyn RunnerWrites>,
    credential: Credential,
    run: &str,
    turn: &str,
    mut incoming: Streaming<TurnRequest>,
) -> mpsc::Receiver<TurnResponse> {
    let Some((session, ids, delivery, sequence)) = owed_turn(feeding, run, turn).await else {
        return mpsc::channel(1).1;
    };
    let mut feeds = Vec::new();
    for id in &ids {
        if let Some(text) = feeding.texts.text(&session, id).await {
            feeds.push(Feed {
                message_id: id.clone(),
                text,
                delivery,
                cause: Some(Cause {
                    stream: format!("runs/{run}"),
                    sequence,
                }),
                sequence,
            });
        }
    }
    let (sender, receiver) = mpsc::channel(feeds.len().max(1));
    let mut pending: Vec<String> = feeds.iter().map(|feed| feed.message_id.clone()).collect();
    for feed in feeds {
        let _ = sender.try_send(wrapped(feed));
    }
    let run = run.to_string();
    tokio::spawn(async move {
        let mut fed = Vec::new();
        let mut refusals = Vec::new();
        while !pending.is_empty() {
            let Ok(Some(message)) = incoming.message().await else {
                break;
            };
            match message.kind {
                Some(turn_request::Kind::Took(took)) => {
                    if let Some(at) = pending.iter().position(|id| *id == took.message_id) {
                        pending.remove(at);
                        // A message the engine only holds is not fed: its own
                        // turn start records it.
                        if took.queued != i32::from(Queued::Held) {
                            fed.push(took.message_id);
                        }
                    }
                }
                Some(turn_request::Kind::Refused(refused)) => {
                    if let Some(at) = pending.iter().position(|id| *id == refused.message_id) {
                        pending.remove(at);
                        refusals.push(refused.message_id);
                    }
                }
                Some(turn_request::Kind::Closing(_)) => break,
                Some(turn_request::Kind::Output(_) | turn_request::Kind::Open(_)) | None => {}
            }
        }
        let fed: Vec<String> = ids.iter().filter(|id| fed.contains(id)).cloned().collect();
        let refused: Vec<String> = ids.into_iter().filter(|id| refusals.contains(id)).collect();
        // At least once: a record that fails leaves the turn owed, and the
        // next attach is told it again.
        for request in [
            fed_record(&run, sequence, &fed),
            refused_record(&run, sequence, &refused),
        ]
        .into_iter()
        .flatten()
        {
            let _ = writes.record(&credential, request).await;
        }
        drop(sender);
    });
    receiver
}

/// The turn `turn` of `run` as the feed owes it: its session, messages,
/// delivery and sequence; none when it is not owed (fed, unknown, or not a
/// sequence).
async fn owed_turn(
    feeding: &Feeding,
    run: &str,
    turn: &str,
) -> Option<(String, Vec<String>, i32, u64)> {
    let sequence: u64 = turn.parse().ok()?;
    let owed = feeding.owed.owed(run, sequence.saturating_sub(1)).await?;
    owed.into_iter().find_map(|due| match due {
        Due::Turn {
            sequence: at,
            session,
            message_ids,
            delivery,
        } if at == sequence => Some((session, message_ids, delivery, sequence)),
        // A steer joined to a turn in flight is fed as a steer.
        Due::Join {
            sequence: at,
            session,
            message_ids,
            ..
        } if at == sequence => Some((
            session,
            message_ids,
            daemon_proto::ctxloom::r#type::v1::Delivery::Steer as i32,
            sequence,
        )),
        _ => None,
    })
}

/// The `Record` of `ids` of `run`'s turn `sequence` fed; none when no
/// message was.
fn fed_record(run: &str, sequence: u64, ids: &[String]) -> Option<RecordRequest> {
    record_of(run, ids, |root| {
        runs_application::turn_fed_book(root, sequence, ids)
    })
}

/// The `Record` of `ids` of `run`'s turn `sequence` the engine refused, which
/// the feed then owes again; none when it refused none.
fn refused_record(run: &str, sequence: u64, ids: &[String]) -> Option<RecordRequest> {
    record_of(run, ids, |root| {
        runs_application::feed_refused_book(root, sequence, ids)
    })
}

/// The run-stream `Record` of the fact `book_of` builds for `run`; none when
/// `ids` is empty.
fn record_of(
    run: &str,
    ids: &[String],
    book_of: impl FnOnce(&Uuid) -> CommandBook,
) -> Option<RecordRequest> {
    if ids.is_empty() {
        return None;
    }
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    let book = book_of(&root);
    let Some(command_page::Body::Fact(fact)) = book.page?.body else {
        return None;
    };
    let payload = fact.payload?;
    Some(RecordRequest {
        stream: OwnStream::Run.into(),
        fact_id: fact.origin?.external_id,
        fact: Some(Any {
            type_url: payload.type_url,
            value: payload.value,
        }),
    })
}

/// The stream of `key` opened at `epoch` ended: if it still holds the turn,
/// what it left unanswered is given back.
fn ended(table: &mut Table, run: &str, key: &(String, String), epoch: u64) {
    let Some(entry) = table.turns.open.get_mut(key) else {
        return;
    };
    if entry.stream.as_ref().map(|(at, _)| *at) != Some(epoch) {
        return;
    }
    entry.stream = None;
    let back: Vec<String> = std::mem::take(&mut entry.unanswered).into_iter().collect();
    table.turns.open.retain(|_, turn| !turn.idle());
    if !back.is_empty() {
        table.turns.give_back(run, back);
    }
}

#[cfg(test)]
#[path = "runner_turn.test.rs"]
mod tests;
