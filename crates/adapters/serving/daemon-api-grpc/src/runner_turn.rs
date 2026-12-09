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

use daemon_proto::runner::{
    attach_response, turn_request, turn_response, Feed, TurnReady, TurnRef, TurnRequest,
    TurnResponse,
};
use tokio::sync::mpsc;
use tonic::Streaming;

use super::{Registry, Table, Unsent, TURN_BACKLOG};
use daemon_api::{Backlogged, NotAttached};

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
