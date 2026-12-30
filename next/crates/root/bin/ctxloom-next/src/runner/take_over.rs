//! A clear that the person types at the agent's terminal: the old run ends as cleared and names the run that goes on, and that run begins
//! in this process, with the agent that is there. Nothing here starts or ends an agent.
//!
//! In order: the lock of the new session's place is taken (the daemon looks at it for the run that goes on, and a free lock reads as a
//! runner that is lost); the old run is told to end as cleared; the new run's store and application are opened; the body's facts, the door's desk and the signals' target
//! go over to the new run; the run begins, naming the run it takes over from, the process and the program's new id.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use futures::future::BoxFuture;
use run_app::{Desk, Driving, Facts};
use run_v2::domain::{RunClient, RunRoot, TookOver};
use runner_wire_grpc::GrpcAsks;
use words_v2::domain::Launch;
use worker_ports::{ConversationId, Process, RecordError, RunRecord, Seen};

use super::life::Host;
use super::run_door::RunDoor;
use super::run_life::{failed, open_store, Cell, Opened, Params};
use crate::error::Failure;
use daemon_node::held;
use worker_ports::RunnerLock as _;

/// The record that tells the run: the run that is current, whichever it is. What the body saw goes to it.
pub(super) struct Current(Mutex<Arc<Facts>>);

impl Current {
    pub(super) fn new(facts: Arc<Facts>) -> Current {
        Current(Mutex::new(facts))
    }

    fn facts(&self) -> Arc<Facts> {
        Arc::clone(&self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn switch(&self, facts: Arc<Facts>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = facts;
    }
}

impl RunRecord for Current {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        let facts = self.facts();
        Box::pin(async move { facts.tell(seen).await })
    }
}

/// What a signal stops: the run that is current.
pub(super) struct Target {
    pub(super) app: Arc<super::run_life::Shop>,
    pub(super) run: String,
    pub(super) driving: Arc<Driving>,
}

/// What a run has in this process.
pub(super) struct Life {
    pub(super) params: Params,
    pub(super) opened: Arc<Opened>,
    pub(super) facts: Arc<Facts>,
    pub(super) driving: Arc<Driving>,
    pub(super) asks: Arc<GrpcAsks>,
    /// The lock of the session's place, held until this process ends.
    pub(super) _lock: Option<worker_ports::Held>,
}

/// What every run of this process shares.
pub(super) struct Shared {
    pub(super) current: Arc<Current>,
    pub(super) door: Arc<RunDoor>,
    pub(super) target: Arc<Mutex<Target>>,
    /// The signal that was heard, if one was: a stop that came before the run that goes on had begun was meant for it too.
    pub(super) signalled: Arc<Mutex<Option<i32>>>,
}

/// The session and the run that go on after a clear in the run `run`: the next session of the same worker, and its first run.
pub(super) fn successor(run: &str) -> Option<(String, String)> {
    let session = worker_rules::session_of(run);
    let (worker, number) = session.rsplit_once('.')?;
    let next: u64 = number.parse::<u64>().ok()?.checked_add(1)?;
    run.rsplit_once('.')?.1.parse::<u64>().ok()?;
    let session = format!("{worker}.{next}");
    Some((session.clone(), format!("{session}.1")))
}

/// Where the record of the run's door lies: beside the one of the run before, under the run's own name.
pub(super) fn record_of(before: &Path, run: &str) -> PathBuf {
    before.with_file_name(format!("{run}.door"))
}

/// What the run that goes on holds.
struct NextRun {
    facts: Arc<Facts>,
    desk: Arc<Desk>,
    driving: Arc<Driving>,
    launch: Launch,
}

/// What the run that goes on holds: its facts, its desk, and its hold of the agent that is there, which began with the launch of the run
/// before, as it was kept, for the new run and the new session.
fn driving_of(
    host: &Host<'_>,
    from: &Life,
    params: &Params,
    opened: &Arc<Opened>,
    (hold, act): (&Cell, &Cell),
    conversation: &ConversationId,
) -> Result<NextRun, Failure> {
    let (run, session) = (&params.run, &params.session);
    let facts = Arc::new(Facts::new(
        RunClient::new(Arc::clone(&opened.app)),
        run,
        false,
        Arc::clone(&host.seams.clock),
    ));
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&opened.app)),
        Arc::clone(&facts),
        Arc::clone(&host.seams.clock),
        params.ask_wait,
        tokio::runtime::Handle::current(),
    ));
    let launch = from
        .driving
        .launched()
        .ok_or_else(|| failed("a typed clear", "the run that was cleared had no launch"))?;
    let mut launch = launch.clone();
    launch.run.clone_from(run);
    launch.conversation = conversation.to_string();
    launch.owed = Vec::new();
    launch.given_before = Vec::new();
    launch.opening.name.clone_from(session);
    let driving = Arc::new(
        Driving::new(
            Arc::clone(&from.driving.body),
            Arc::clone(&facts),
            Arc::clone(&desk),
            from.driving.setting.clone(),
            tokio::runtime::Handle::current(),
        )
        .reading(Arc::clone(&from.driving.reading)),
    );
    driving.took_over(&launch);
    let _ = hold.set(Arc::clone(&driving));
    let _ = act.set(Arc::clone(&driving));
    let _ = hold.set(Arc::clone(&driving));
    let _ = act.set(Arc::clone(&driving));
    Ok(NextRun {
        facts,
        desk,
        driving,
        launch,
    })
}

/// How long the run that goes on waits for the daemon to make its key, once the end of the run before is told: the daemon makes it as the
/// session ends, and a runner that reads the record before it is there attaches only at its next try, which a clock that is held may never
/// bring. A daemon that is away is not waited for longer: the runner goes on, and attaches when it can.
const KEY_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Waits, for a bound, until the record of the run's door is there.
async fn wait_for_the_key(host: &Host<'_>, record: &Path) {
    let _ = tokio::time::timeout(KEY_WITHIN, async {
        while !host.fs.exists(record).unwrap_or(false) {
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
}

/// The run `from` ends as cleared, and its successor begins in this process with the agent that is there.
pub(super) async fn take_over(
    host: &Host<'_>,
    shared: &Shared,
    from: &Life,
    (conversation, process): (ConversationId, Process),
) -> Result<Life, Failure> {
    let (session, run) = successor(&from.params.run).ok_or_else(|| {
        failed(
            "a typed clear",
            format!("{} has no run that goes on", from.params.run),
        )
    })?;
    let mut params = from.params.clone();
    params.run.clone_from(&run);
    params.session.clone_from(&session);
    params.record = record_of(&from.params.record, &run);
    let worker = params.worker();
    // The daemon looks at the lock of the session's place for the run that goes on: it is held before the run is told.
    let locks = worker_host::FileLocks::new(host.places.clone(), Arc::clone(&host.fs))
        .with_moments(Arc::clone(&host.seams.moments));
    let lock = locks.take(&worker).map_err(crate::error::boxed)?;
    held::record(&host.fs, host.places, &worker, &run)
        .map_err(|e| failed("what the runner says of itself", e))?;
    from.facts
        .cleared(&run)
        .await
        .map_err(|e| failed("the end of the run that was cleared", e))?;
    wait_for_the_key(host, &params.record).await;
    let hold = Cell::default();
    let act = Cell::default();
    let acting = Arc::clone(&act);
    let opened = Arc::new(
        open_store(
            host,
            &params,
            &hold,
            Arc::new(move || {
                if let Some(driving) = acting.get() {
                    driving.end(words_v2::domain::Ending::Stopped);
                }
            }),
        )
        .await?,
    );
    let NextRun {
        facts,
        desk,
        driving,
        launch,
    } = driving_of(host, from, &params, &opened, (&hold, &act), &conversation)?;
    // What the agent does from here on is told to the new run.
    shared.current.switch(Arc::clone(&facts));
    shared.door.switch(desk);
    *shared.target.lock().unwrap_or_else(PoisonError::into_inner) = Target {
        app: Arc::clone(&opened.app),
        run: run.clone(),
        driving: Arc::clone(&driving),
    };
    let id = uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        format!("{run}/begin").as_bytes(),
    );
    RunClient::new(Arc::clone(&opened.app))
        .begin_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(&run))))
        .launch(launch)
        .took_over(TookOver {
            from_run: from.params.run.clone(),
            pid: process.pid,
            process_started: process.started.clone(),
            conversation: conversation.to_string(),
        })
        .send(
            Uuid::from_bytes(*id.as_bytes()),
            std::time::Duration::from_secs(10),
        )
        .await
        .map_err(|e| failed("the run that goes on", e))?;
    // A hang-up or a terminate that was heard while this run was being made stopped the agent of the run before: the run that goes on is
    // over with it, though no word of the agent's exit came to it.
    if shared
        .signalled
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
    {
        facts.ending(words_v2::domain::Ending::Stopped);
        facts
            .end_now(words_v2::domain::Ending::Stopped)
            .await
            .map_err(|e| failed("the end of the run that goes on", e))?;
    }
    let asks = Arc::new(GrpcAsks::for_session(
        Arc::clone(&host.fs),
        params.record.clone(),
        params.session.clone(),
    ));
    Ok(Life {
        params,
        opened,
        facts,
        driving,
        asks,
        _lock: Some(lock),
    })
}

#[cfg(test)]
#[path = "take_over.test.rs"]
mod tests;
