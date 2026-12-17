//! The dead letters the kernel keeps, surveyed from the store the daemon
//! alone opens: what doctor's `dead-letters` row says, and what the stuck
//! notices are made of.
//!
//! angzarr keeps a letter per stream and answers them per aggregate
//! (`DeadLetterStore::dead_lettered`), with no listing across aggregates, and
//! a stream only a letter is about is no stream `list_streams` lists. So the
//! survey asks every aggregate the daemon registers ([`AGGREGATES`]) and any
//! other that has a stream.

use std::collections::BTreeSet;
use std::sync::Arc;

use angzarr_embedded::v1::angzarr_dead_letter::Why;
use angzarr_embedded::v1::Cover;
use angzarr_embedded::{
    DeadLetter, DeadLetterAt, DeadLetterStore, ListStreams, StoreError, StreamRef,
};
use doctor_checks::DeadLetterFinding;

use crate::setup_reads::DeadLetterSource;

/// Every aggregate the daemon registers.
const AGGREGATES: [&str; 14] = [
    approvals::APPROVALS_DOMAIN,
    approvals::APPROVAL_NAMES_DOMAIN,
    distill_runs::DISTILL_RUN_DOMAIN,
    library_tree::LIBRARY_DOMAIN,
    projects::PROJECTS_DOMAIN,
    projects::PROJECT_NAMES_DOMAIN,
    runs::RUN_DOMAIN,
    scheduler::SCHEDULER_DOMAIN,
    sessions::NAMES_DOMAIN,
    sessions::SESSION_DOMAIN,
    station::STATION_DOMAIN,
    tree_viewers::TREE_VIEWERS_DOMAIN,
    trust::TRUST_DOMAIN,
    user_settings::SETTINGS_DOMAIN,
];

/// Every dead letter the store keeps, in aggregate then stream order.
pub(crate) async fn survey<S>(store: &S) -> Result<Vec<DeadLetter>, StoreError>
where
    S: DeadLetterStore + ListStreams,
{
    let mut aggregates: BTreeSet<String> = AGGREGATES.iter().map(|a| a.to_string()).collect();
    aggregates.extend(
        store
            .list_streams(None)
            .await?
            .into_iter()
            .map(|(cover, _head)| cover.aggregate),
    );
    let mut letters = Vec::new();
    for aggregate in &aggregates {
        for cover in store.dead_lettered(aggregate).await? {
            letters.extend(store.dead_letters(StreamRef::try_from(&cover)?).await?);
        }
    }
    Ok(letters)
}

/// The survey as doctor's row asks it: from a request served on one of the
/// daemon's runtime workers, which the survey's reads may block (the setup
/// reads are blocking use cases), so the worker is handed over while it waits.
/// Built inside the runtime.
pub(crate) fn source<S>(store: Arc<S>, boards: daemon_board::Boards) -> DeadLetterSource
where
    S: DeadLetterStore + ListStreams + Send + Sync + 'static,
{
    let runtime = tokio::runtime::Handle::current();
    Arc::new(move || {
        let surveyed = tokio::task::block_in_place(|| runtime.block_on(survey(&*store)));
        surveyed
            .map(|letters| {
                let board = boards.board();
                letters
                    .iter()
                    .map(|letter| DeadLetterFinding {
                        session: harp_of(&board, letter),
                        ..finding(letter)
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())
    })
}

/// The store as the daemon's source of dead letters for its plan.
pub(crate) struct StoreLetters<S>(pub(crate) Arc<S>);

impl<S> daemon_application::StuckLetters for StoreLetters<S>
where
    S: DeadLetterStore + ListStreams + Send + Sync + 'static,
{
    fn survey(
        &self,
    ) -> run_ports::BoxFuture<'_, Result<Vec<session_policies::StuckLetter>, String>> {
        Box::pin(async move {
            let letters = survey(&*self.0).await.map_err(|e| e.to_string())?;
            Ok(letters.iter().map(stuck_letter).collect())
        })
    }
}

/// `letter` as the plan tells of it.
pub(crate) fn stuck_letter(letter: &DeadLetter) -> session_policies::StuckLetter {
    session_policies::StuckLetter {
        aggregate: letter.stream.aggregate.clone(),
        root: letter
            .stream
            .root
            .as_ref()
            .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default(),
        at: match letter.at {
            DeadLetterAt::Sequence(n) => format!("seq:{n}"),
            DeadLetterAt::Command(id) => format!("command:{id}"),
        },
        component: letter.letter.source_component.clone(),
        why: why(&letter.letter.why),
    }
}

/// The harp of the session `letter` is about, as the board folds it: a
/// session stream's own, a run stream's session's; none for a stream the
/// board does not hold or another aggregate's. The board is the daemon's
/// read model, read here in the application layer, never inside a projector.
fn harp_of(board: &daemon_board::Board, letter: &DeadLetter) -> Option<String> {
    let root = letter
        .stream
        .root
        .as_ref()
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())?
        .hyphenated()
        .to_string();
    let session = match letter.stream.aggregate.as_str() {
        sessions::SESSION_DOMAIN => root,
        runs::RUN_DOMAIN => board.run_of_root(&root)?.state.session.clone(),
        _ => return None,
    };
    Some(board.session(&session)?.harp.clone())
}

/// `letter` as doctor says it.
pub(crate) fn finding(letter: &DeadLetter) -> DeadLetterFinding {
    DeadLetterFinding {
        component: letter.letter.source_component.clone(),
        stream: stream_text(&letter.stream),
        session: None,
        why: why(&letter.letter.why),
    }
}

/// The stream as `aggregate/root`, the edition after an `@`.
fn stream_text(cover: &Cover) -> String {
    let root = cover
        .root
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    match &cover.edition {
        Some(edition) => format!("{}/{root}@{edition}", cover.aggregate),
        None => format!("{}/{root}", cover.aggregate),
    }
}

/// The key a letter was given up on: a reason's code, or the name of the
/// refusal or transport answer's type (the last segment of its type URL).
fn why(why: &Option<Why>) -> String {
    let type_name = |url: &str| url.rsplit('/').next().unwrap_or(url).to_string();
    match why {
        Some(Why::Reason(reason)) => reason.code.clone(),
        Some(Why::Refusal(any)) => type_name(&any.type_url),
        Some(Why::Transport(any)) => type_name(&any.type_url),
        None => String::new(),
    }
}

#[cfg(test)]
#[path = "dead_letters.test.rs"]
mod tests;
