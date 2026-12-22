//! The daemon's side of the runner protocol's Turn stream (design 3.3): one
//! per turn of a driven session, dialled by the runner when the control
//! stream says `TurnReady`.
//!
//! Each turn the run feed owes is served here: the runner dials its Turn
//! stream when the control stream says `TurnReady`, each message the turn
//! names is fed down it, and what the runner's engine took or refused comes
//! back up and is recorded on the run (`RecordTurnFed`, `RecordFeedRefused`),
//! after which the feed owes the refused again. The durable record of a feed
//! is those facts, never this.

use angzarr_coordinator::angzarr_proto::v1::{fact_page, ReferenceBook, Uuid};
use angzarr_coordinator::Credential;
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{
    turn_request, turn_response, Cause, Feed, OwnStream, RecordRequest, TurnRequest, TurnResponse,
};
use tokio::sync::mpsc;
use tonic::Streaming;

use super::{Feeding, RunnerWrites};
use daemon_api::Due;

/// How long after its first failed fed record a turn waits to be told again; each further failure
/// of the same turn doubles it.
const RETELL_BASE: std::time::Duration = std::time::Duration::from_millis(250);

/// How many times a turn is told again on one attach after its fed record failed. Past it the turn
/// waits for the runner's next attach, as before: a store that stays away is not asked in a loop.
const RETELL_LIMIT: u32 = 8;

/// The turns whose fed record failed and are to be told to their runner again on the same attach,
/// paced. The Turn stream notes a failure here; the control stream of the run takes what is due
/// and tells it ([`Told::again`](super::Told)). Nothing is recorded: the feed still owes each turn
/// (nothing was handed, rule 6), and this only says the control stream should look again.
pub(crate) struct Retell {
    base: std::time::Duration,
    limit: u32,
    state: std::sync::Mutex<RetellState>,
}

#[derive(Default)]
struct RetellState {
    /// Per run: the turns whose pause is over, and the wake of its control stream.
    due: std::collections::BTreeMap<String, Waiting>,
    /// Failures in a row of each (run, turn).
    failures: std::collections::BTreeMap<(String, u64), u32>,
}

#[derive(Default)]
struct Waiting {
    turns: std::collections::BTreeSet<u64>,
    wake: std::sync::Arc<tokio::sync::Notify>,
}

impl Default for Retell {
    fn default() -> Retell {
        Retell::paced(RETELL_BASE, RETELL_LIMIT)
    }
}

impl Retell {
    /// A retell that waits `base` after a turn's first failure (doubling after each) and tells a
    /// turn again at most `limit` times.
    pub(crate) fn paced(base: std::time::Duration, limit: u32) -> Retell {
        Retell {
            base,
            limit,
            state: std::sync::Mutex::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, RetellState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The wake of `run`'s control stream: it fires when a turn of the run is due again.
    pub(crate) fn wake(&self, run: &str) -> std::sync::Arc<tokio::sync::Notify> {
        std::sync::Arc::clone(&self.state().due.entry(run.to_string()).or_default().wake)
    }

    /// The turns of `run` due to be told again, taken.
    pub(crate) fn take(&self, run: &str) -> std::collections::BTreeSet<u64> {
        self.state()
            .due
            .get_mut(run)
            .map(|due| std::mem::take(&mut due.turns))
            .unwrap_or_default()
    }

    /// The control stream of `run` that was woken by `wake` ended: what it was owed again is no
    /// more. A later attach of the run holds its own wake and keeps its place.
    pub(crate) fn forget(&self, run: &str, wake: &std::sync::Arc<tokio::sync::Notify>) {
        let mut state = self.state();
        if state
            .due
            .get(run)
            .is_some_and(|due| std::sync::Arc::ptr_eq(&due.wake, wake))
        {
            state.due.remove(run);
            state.failures.retain(|(failed, _), _| failed != run);
        }
    }

    /// The fed record of turn `turn` of `run` was recorded: its failures are over.
    fn recorded(&self, run: &str, turn: u64) {
        self.state().failures.remove(&(run.to_string(), turn));
    }

    /// The fed record of turn `turn` of `run` failed: after a pause that doubles with each failure
    /// in a row, the control stream of the run is woken to tell it again, up to the limit.
    fn failed(self: &std::sync::Arc<Self>, run: &str, turn: u64) {
        let key = (run.to_string(), turn);
        let failures = {
            let mut state = self.state();
            let failures = state.failures.entry(key).or_insert(0);
            *failures += 1;
            *failures
        };
        if failures > self.limit {
            return;
        }
        let pause = self.base * 2u32.saturating_pow(failures - 1);
        let (retell, run) = (std::sync::Arc::clone(self), run.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(pause).await;
            let mut state = retell.state();
            // A control stream that ended in the pause has nobody to tell.
            if let Some(due) = state.due.get_mut(&run) {
                due.turns.insert(turn);
                due.wake.notify_one();
            }
        });
    }
}

fn wrapped(feed: Feed) -> TurnResponse {
    TurnResponse {
        kind: Some(turn_response::Kind::Feed(feed)),
    }
}

/// A book's fact as the runner's `Record` of it on `stream`.
fn record_of_book(stream: OwnStream, book: ReferenceBook) -> Option<RecordRequest> {
    let page = book.page?;
    let payload = page.payload?;
    let Some(fact_page::Provenance::External(origin)) = page.provenance else {
        return None;
    };
    Some(RecordRequest {
        stream: stream.into(),
        fact_id: origin.external_id,
        fact: Some(Any {
            type_url: payload.type_url,
            value: payload.value.to_vec(),
        }),
        tree: String::new(),
    })
}

/// The `Record` that the clear `clear_id` of `session` is about to be handed
/// (recorded before the hand, on the session's stream); none for ids that
/// are no UUIDs.
pub(super) fn clear_handed_record(session: &str, clear_id: &str) -> Option<RecordRequest> {
    let root = uuid::Uuid::parse_str(session).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    record_of_book(
        OwnStream::Session,
        runs_application::clear_handed_book(&root, session, clear_id),
    )
}

/// The `Record` of the grant of an outage warning at the runner's attach
/// number `attach`, on `run`'s stream; none for a run that is no UUID.
pub(super) fn outage_warn_record(run: &str, attach: u64) -> Option<RecordRequest> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    record_of_book(
        OwnStream::Run,
        runs_application::outage_warn_book(&root, attach),
    )
}

/// The `Record` that the daemon is back, at the runner's attach number
/// `attach`, after an outage that warned the engine of `run`; none for a run
/// that is no UUID.
pub(super) fn outage_back_record(run: &str, attach: u64) -> Option<RecordRequest> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    record_of_book(
        OwnStream::Run,
        runs_application::outage_back_book(&root, attach),
    )
}

/// The `Record` that the clear `clear_id` was handed to `run`'s runner, on the
/// run's stream: the feed owes it no more.
pub(super) fn clear_fed_record(run: &str, clear_id: &str) -> Option<RecordRequest> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    record_of_book(
        OwnStream::Run,
        runs_application::clear_fed_book(&root, clear_id),
    )
}

/// The Turn stream of a run's turn `turn` (the sequence of the `TurnQueued`
/// that owes it), served from the run feed: each message the turn names, whose
/// text is known, is fed down it with that sequence, after its fed record
/// (`RecordTurnFed`, keyed by the run, the sequence and the message,
/// `runs::turn_fed_key`), so a turn answered again, as a client that
/// re-attaches does, is a DUPLICATE and changes nothing. A turn that is no
/// longer owed answers an empty stream.
/// Each message is recorded fed BEFORE it is sent (rule 6); what the engine
/// refuses, or only holds, is recorded refused (`RecordFeedRefused`), which
/// un-feeds it, and the feed owes those messages again at the turn's place.
pub(super) async fn fed_from_feed(
    feeding: &Feeding,
    writes: std::sync::Arc<dyn RunnerWrites>,
    credential: Credential,
    run: &str,
    turn: &str,
    mut incoming: Streaming<TurnRequest>,
) -> mpsc::Receiver<TurnResponse> {
    let Some(OwedTurn {
        session,
        ids,
        delivery,
        sequence,
        attempts,
        retry,
    }) = owed_turn(feeding, run, turn).await
    else {
        return mpsc::channel(1).1;
    };
    let mut feeds = Vec::new();
    for id in &ids {
        if let Some(text) = feeding.texts.text(&session, id, retry).await {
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
    let run = run.to_string();
    let retell = std::sync::Arc::clone(&feeding.retell);
    tokio::spawn(async move {
        // Rule 6, record before the hand: each message is recorded fed before
        // it is sent down the stream, so a host lost between the two has it
        // consumed (lost, accepted) and never owed to a run that resumes the
        // conversation that may hold it. One whose record fails is not sent,
        // nor are the ones behind it: the feed still owes them.
        let mut pending: Vec<String> = Vec::new();
        for feed in feeds {
            let ids = [feed.message_id.clone()];
            let Some(request) = fed_record(&run, sequence, &ids, attempts) else {
                break;
            };
            // Rule 6: a DUPLICATE answer does nothing. Only a record this call applied is
            // handed over; one recorded before (answered Duplicate) was handed then, and handing
            // it again would put it to the engine with no record that folds to stop it.
            match writes.record(&credential, None, request).await {
                Ok(answered) if applied(&answered) => retell.recorded(&run, sequence),
                // The write did not reach the store: nothing was handed and the feed still owes
                // the turn, which the control stream told once. Tell it again, paced.
                Err(_) => {
                    retell.failed(&run, sequence);
                    break;
                }
                // A duplicate was handed when it was first recorded.
                Ok(_) => break,
            }
            if sender.send(wrapped(feed)).await.is_err() {
                break;
            }
            pending.push(ids[0].clone());
        }
        // What came back refused is not handed over: owed again. One the engine
        // only HELD stays recorded fed: its adapter writes it itself when the
        // turn ends, so a host lost after that write must not owe it again
        // (rule 6; the runner un-feeds it when its engine exits holding it).
        let mut unhanded = Vec::new();
        while !pending.is_empty() {
            let Ok(Some(message)) = incoming.message().await else {
                break;
            };
            match message.kind {
                Some(turn_request::Kind::Took(took)) => {
                    if let Some(at) = pending.iter().position(|id| *id == took.message_id) {
                        pending.remove(at);
                    }
                    // What the engine did with the hand is the engine's to say: an interrupt
                    // it took as the cut of the turn in flight is recorded as observed (at
                    // least once: a failed record is the same fact on a resend, keyed so).
                    if took.queued == i32::from(daemon_proto::runner::Queued::Interrupting) {
                        if let Some(request) = observed_record(&run, sequence, &took.message_id) {
                            let _ = writes.record(&credential, None, request).await;
                        }
                    }
                }
                Some(turn_request::Kind::Refused(refused)) => {
                    if let Some(at) = pending.iter().position(|id| *id == refused.message_id) {
                        pending.remove(at);
                        unhanded.push(refused.message_id);
                    }
                }
                Some(turn_request::Kind::Closing(_)) => break,
                Some(turn_request::Kind::Output(_) | turn_request::Kind::Open(_)) | None => {}
            }
        }
        let unhanded: Vec<String> = ids.into_iter().filter(|id| unhanded.contains(id)).collect();
        // At least once: a record that fails leaves the message recorded fed,
        // lost to the next run, as the ruling accepts.
        if let Some(request) = refused_record(&run, sequence, &unhanded, attempts) {
            let _ = writes.record(&credential, None, request).await;
        }
        drop(sender);
    });
    receiver
}

/// Whether the write `answered` was applied now, not answered as a duplicate of an earlier one.
fn applied(answered: &daemon_proto::runner::RecordResponse) -> bool {
    answered.accepted.as_ref().is_some_and(|accepted| {
        accepted.delivery == i32::from(daemon_proto::runner::WriteDelivery::Applied)
    })
}

/// A turn the feed owes a run, as the Turn stream serves it.
struct OwedTurn {
    session: String,
    ids: Vec<String>,
    delivery: i32,
    sequence: u64,
    attempts: u32,
    retry: bool,
}

/// The turn `turn` of `run` as the feed owes it: its session, messages,
/// delivery, sequence and whether it retries a lost turn; none when it is not
/// owed (fed, unknown, or not a sequence).
async fn owed_turn(feeding: &Feeding, run: &str, turn: &str) -> Option<OwedTurn> {
    let sequence: u64 = turn.parse().ok()?;
    let owed = feeding.owed.owed(run, sequence.saturating_sub(1)).await?;
    owed.into_iter().find_map(|due| match due {
        Due::Turn {
            sequence: at,
            session,
            message_ids,
            delivery,
            attempts,
            retry,
        } if at == sequence => Some(OwedTurn {
            session,
            ids: message_ids,
            delivery,
            sequence,
            attempts,
            retry,
        }),
        _ => None,
    })
}

/// The `Record` of `ids` of `run`'s turn `sequence` fed; none when no
/// message was.
fn fed_record(run: &str, sequence: u64, ids: &[String], attempts: u32) -> Option<RecordRequest> {
    record_of(run, ids, |root| {
        runs_application::turn_fed_book_attempt(root, sequence, ids, attempts)
    })
}

/// The `Record` of `ids` of `run`'s turn `sequence` the engine refused, which
/// the feed then owes again; none when it refused none.
fn refused_record(
    run: &str,
    sequence: u64,
    ids: &[String],
    attempts: u32,
) -> Option<RecordRequest> {
    record_of(run, ids, |root| {
        runs_application::feed_refused_book(root, sequence, ids, attempts)
    })
}

/// The `Record` that the engine of `run` took the interrupt `id` of the turn `sequence` as the cut
/// of the turn in flight.
fn observed_record(run: &str, sequence: u64, id: &str) -> Option<RecordRequest> {
    let ids = [id.to_string()];
    record_of(run, &ids, |root| {
        runs_application::interrupt_observed_book(root, sequence, &ids)
    })
}

/// The run-stream `Record` of the fact `book_of` builds for `run`; none when
/// `ids` is empty.
fn record_of(
    run: &str,
    ids: &[String],
    book_of: impl FnOnce(&Uuid) -> ReferenceBook,
) -> Option<RecordRequest> {
    if ids.is_empty() {
        return None;
    }
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = Uuid {
        value: root.as_bytes().to_vec().into(),
    };
    record_of_book(OwnStream::Run, book_of(&root))
}

#[cfg(test)]
#[path = "runner_turn.test.rs"]
mod tests;
