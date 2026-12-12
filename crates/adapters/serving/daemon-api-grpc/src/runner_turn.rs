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

use angzarr_coordinator::angzarr_proto::v1::{command_page, CommandBook, Uuid};
use angzarr_coordinator::Credential;
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{
    turn_request, turn_response, Cause, Feed, OwnStream, Queued, RecordRequest, TurnRequest,
    TurnResponse,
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
fn record_of_book(stream: OwnStream, book: CommandBook) -> Option<RecordRequest> {
    let Some(command_page::Body::Fact(fact)) = book.page?.body else {
        return None;
    };
    let payload = fact.payload?;
    Some(RecordRequest {
        stream: stream.into(),
        fact_id: fact.origin?.external_id,
        fact: Some(Any {
            type_url: payload.type_url,
            value: payload.value,
        }),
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
    let Some((session, ids, delivery, sequence, attempts)) = owed_turn(feeding, run, turn).await
    else {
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
            refused_record(&run, sequence, &refused, attempts),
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
) -> Option<(String, Vec<String>, i32, u64, u32)> {
    let sequence: u64 = turn.parse().ok()?;
    let owed = feeding.owed.owed(run, sequence.saturating_sub(1)).await?;
    owed.into_iter().find_map(|due| match due {
        Due::Turn {
            sequence: at,
            session,
            message_ids,
            delivery,
            attempts,
        } if at == sequence => Some((session, message_ids, delivery, sequence, attempts)),
        // A steer joined to a turn in flight is fed as a steer.
        Due::Join {
            sequence: at,
            session,
            message_ids,
            attempts,
            ..
        } if at == sequence => Some((
            session,
            message_ids,
            daemon_proto::ctxloom::r#type::v1::Delivery::Steer as i32,
            sequence,
            attempts,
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

#[cfg(test)]
#[path = "runner_turn.test.rs"]
mod tests;
