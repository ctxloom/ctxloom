//! The daemon on angzarr: the policies that carry the worker's wishes to its run, the reactors that start the work of the outside
//! world, and the doors to the worker (the person's and the runner's).

angzarr_embedded::include_generated!();

pub mod answerer;
pub mod child_told;
pub mod closing;
pub mod core;
pub mod default_answer_to_run;
pub mod default_clear_to_run;
pub mod default_close_tree;
pub mod default_end_by_force;
pub mod default_note_end;
pub mod default_post_to_run;
pub mod default_start_runner;
pub mod default_stop_to_run;
pub mod default_title;
pub mod default_watch_runner;
mod facts;
pub mod items;
pub mod judge;
pub mod keeper;
pub mod library_changes;
pub mod open_text;
pub mod ports;
pub mod recorded;
pub mod recover;
pub mod shop;
pub mod watching;
pub mod work;

pub use facts::WorkerFacts;

use angzarr_embedded::{Misconfigured, Registry};
use angzarr_store_sqlite::sqlx::SqlitePool;

use crate::default_answer_to_run::DefaultAnswerToRun;
use crate::default_clear_to_run::DefaultClearToRun;
use crate::default_close_tree::DefaultCloseTree;
use crate::default_end_by_force::DefaultEndByForce;
use crate::default_note_end::DefaultNoteEnd;
use crate::default_post_to_run::DefaultPostToRun;
use crate::default_start_runner::DefaultStartRunner;
use crate::default_stop_to_run::DefaultStopToRun;
use crate::default_title::DefaultTitle;
use crate::default_watch_runner::DefaultWatchRunner;
use crate::work::Work;

/// The names of every component that the daemon has events to catch up on after a start, which asks for each in turn: its own
/// policies and reactors, the projectors, and the policy of the alarms. Read from the generated descriptors of the crates that hold
/// them, so a component added to a proto is in it.
pub fn components() -> Vec<&'static str> {
    let named = |set: &'static [(&'static str, &'static [u8])]| set.iter().map(|(name, _)| *name);
    named(descriptors::DESCRIPTORS)
        .chain(named(worker_alarms::descriptors::DESCRIPTORS))
        .chain(named(worker_list::descriptors::DESCRIPTORS))
        .collect()
}

/// Registers the worker, its alarms' policy, the daemon's policies and reactors and the projectors, with what each needs of the host
/// (`work` for the reactors, the `pool` of the daemon's own file for the projectors). The scheduler and the remote run are the
/// composition's own.
pub fn register_all(
    registry: &mut Registry,
    work: &Work,
    pool: &SqlitePool,
) -> Result<(), Misconfigured> {
    let work_texts = std::sync::Arc::clone(&work.texts);
    let work = || Some(work.clone());
    worker::register_worker(registry, worker::default_worker::DefaultWorker::default)?;
    ::library_changes::register_library_changes(
        registry,
        ::library_changes::default_library_changes::DefaultLibraryChanges::default,
    )?;
    worker_alarms::register_worker_alarms(
        registry,
        worker_alarms::default_worker_alarms::DefaultWorkerAlarms,
    )?;
    register_post_to_run(registry, DefaultPostToRun { work: work() })?;
    register_stop_to_run(registry, DefaultStopToRun { work: work() })?;
    register_clear_to_run(registry, DefaultClearToRun { work: work() })?;
    register_answer_to_run(registry, DefaultAnswerToRun { work: work() })?;
    register_start_runner(registry, DefaultStartRunner { work: work() })?;
    register_watch_runner(registry, DefaultWatchRunner { work: work() })?;
    register_end_by_force(registry, DefaultEndByForce { work: work() })?;
    register_close_tree(registry, DefaultCloseTree { work: work() })?;
    register_note_end(registry, DefaultNoteEnd { work: work() })?;
    register_title(registry, DefaultTitle { work: work() })?;
    let pool = Some(pool.clone());
    worker_list::register_worker_list(
        registry,
        worker_list::default_worker_list::DefaultWorkerList { pool: pool.clone() },
    )?;
    worker_list::register_transcript(
        registry,
        worker_list::default_transcript::DefaultTranscript {
            pool: pool.clone(),
            news: Some(worker_list::default_transcript::News({
                let texts = std::sync::Arc::clone(&work_texts);
                std::sync::Arc::new(move || texts.news())
            })),
        },
    )?;
    worker_list::register_inbox(registry, worker_list::default_inbox::DefaultInbox { pool })?;
    Ok(())
}
