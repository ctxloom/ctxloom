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
                Ok(answered) if applied(&answered) => {}
                _ => break,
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
