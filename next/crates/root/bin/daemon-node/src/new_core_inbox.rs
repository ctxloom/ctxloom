//! The inbox of the new core, as the person's door asks for it: the entries that the asks of the runs make (the projector `inbox` of
//! `session-views`), and the person's answer as the fact RecordAskAnswered to the run, over the connection that its runner opened.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_store_sqlite::SqliteStore;
use run_v2::domain::{RunClient, RunRoot, Who};
use session_views::{InboxRow, Views};
use worker_ports::{
    CallId, DoorError, Entry, EntryDetail, EntryDone, EntryKind, PersonFailure, Refusal, Reply,
    WorkerName,
};
use worker_rules::At;

type Shop = angzarr_embedded_host::App<Arc<SqliteStore>>;

/// How long the person is kept waiting for a runner that does not answer: the answer is not kept for one that cannot be reached.
const RUNNER_WITHIN: Duration = Duration::from_secs(10);

fn unavailable(why: impl std::fmt::Display) -> PersonFailure {
    PersonFailure::Unavailable(DoorError::new(why.to_string()))
}

fn entry_of(row: &InboxRow) -> Entry {
    Entry {
        name: row.name.clone(),
        kind: EntryKind::Permission,
        // A one-off request has no worker: the entry is of its session.
        from: WorkerName::from(row.session.as_str()),
        until: Some(at(row.until)),
        what: row.what.clone(),
        how: row.ended.as_ref().map(|(how, _)| how.clone()),
    }
}

fn at(seconds: i64) -> At {
    At::from_unix(Duration::from_secs(u64::try_from(seconds).unwrap_or(0)))
}

fn found(rows: Vec<InboxRow>, name: &str) -> Reply<InboxRow> {
    rows.into_iter()
        .find(|row| row.name == name)
        .ok_or_else(|| {
            Refusal::NoSuchEntry {
                entry: name.to_owned(),
            }
            .into()
        })
}

/// An entry that has ended is told so: how, and since when.
fn ended(row: &InboxRow) -> Option<PersonFailure> {
    row.ended.as_ref().map(|(how, since)| {
        Refusal::EntryEnded {
            entry: row.name.clone(),
            since: at(*since),
            how: how.clone(),
        }
        .into()
    })
}

pub(crate) async fn list(views: &Views, ended: bool) -> Reply<Vec<Entry>> {
    let rows = views.inbox(ended).await.map_err(unavailable)?;
    Ok(rows.iter().map(entry_of).collect())
}

pub(crate) async fn show(views: &Views, name: String) -> Reply<EntryDetail> {
    let row = found(views.inbox(true).await.map_err(unavailable)?, &name)?;
    if let Some(failure) = ended(&row) {
        return Err(failure);
    }
    Ok(EntryDetail {
        entry: entry_of(&row),
        detail: row.what,
        options: row.options,
    })
}

/// The person answers an ask: the run holds the turn and decides. An answer that is none of the options is refused here; one that comes
/// when the run has declined the ask meanwhile records nothing, and the person is told that it was late. A runner that cannot be reached
/// is told too, and nothing is kept.
pub(crate) async fn answer(
    views: &Views,
    app: &Arc<Shop>,
    call: &CallId,
    name: String,
    option: String,
) -> Reply<EntryDone> {
    let row = found(views.inbox(true).await.map_err(unavailable)?, &name)?;
    if let Some(failure) = ended(&row) {
        return Err(failure);
    }
    if !row.options.contains(&option) {
        return Err(Refusal::NotAnOption {
            entry: name,
            options: row.options,
        }
        .into());
    }
    let fact = format!("answer:{}", call.as_str());
    let sent = RunClient::new(Arc::clone(app))
        .record_ask_answered(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(
            &row.run,
        ))))
        .call(row.call.clone())
        .option(option)
        .who(Who::User)
        .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(RUNNER_WITHIN));
    let recorded = tokio::time::timeout(RUNNER_WITHIN, sent)
        .await
        .map_err(|_| unavailable("its runner does not answer: the answer is not kept"))?
        .map_err(|e| unavailable(format!("its runner cannot be reached: {e}")))?;
    let events = recorded
        .events()
        .map_err(|e| unavailable(format!("what the run recorded cannot be read: {e}")))?;
    // A fact that records nothing is one that came when the ask had ended: the run decided first.
    Ok(EntryDone {
        name,
        waits: false,
        late: events.is_empty(),
    })
}

/// What was said in the session that `name` names (the session's own name, or its run's): the messages that were handed over, each turn
/// with the answer that ended it. A name that no session of the new core has is no such worker.
pub(crate) async fn transcript(views: &Views, name: String) -> Reply<worker_ports::Transcript> {
    use worker_ports::{Transcript, Turn, TurnHow, TurnMessage};
    // A worker's name is all of its sessions, in order; a session's or a run's name is that session alone.
    let sessions: Vec<String> = match views
        .workers()
        .await
        .map_err(unavailable)?
        .into_iter()
        .find(|w| w.name == name)
    {
        Some(w) if w.session > 0 => (1..=w.session)
            .map(|n| worker_app::default_to_session::session_name(&w.name, n))
            .collect(),
        _ => vec![worker_rules::session_of(&name).to_owned()],
    };
    let listed = views.list().await.map_err(unavailable)?;
    if !sessions
        .iter()
        .any(|s| listed.iter().any(|row| row.session == *s))
    {
        return Err(Refusal::NoSuchWorker { worker: name }.into());
    }
    let session = name.clone();
    let mut said = Vec::new();
    for one in &sessions {
        said.extend(views.transcript(one).await.map_err(unavailable)?);
    }
    let mut turns = Vec::new();
    let mut messages = Vec::new();
    for piece in said {
        match piece.kind.as_str() {
            "given" => messages.push(TurnMessage {
                id: worker_rules::MessageId::from(
                    format!("{session}.{}", messages.len() + 1).as_str(),
                ),
                from: None,
                way: worker_rules::Way::Wake,
                text: piece.text,
                again: false,
            }),
            _ => turns.push(Turn {
                messages: std::mem::take(&mut messages),
                text: piece.text,
                how: TurnHow::Answered,
                cut: false,
            }),
        }
    }
    Ok(Transcript {
        turns,
        behind: false,
    })
}
