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
use file_system::Fs;
use futures::future::BoxFuture;
use run_app::{Desk, Driving, Facts};
use run_v2::domain::{RunClient, RunRoot, TookOver};
use runner_wire_grpc::GrpcAsks;
use words_v2::domain::Launch;
use worker_host::Places;
use worker_ports::{ConversationId, Moments, Process, RecordError, RunRecord, Seen};

use super::host::Host;
use super::run_door::RunDoor;
use super::run_life::{failed, open_store, Cell, Opened, Params, CLEARED};
use crate::error::boxed;
use crate::error::Failure;
use daemon_node::held;
use worker_ports::RunnerLock as _;

/// Where what the body hears goes: to the run that is current, or, from the moment that a clear is typed until the run that goes on has
/// begun, nowhere yet. What was heard in that time is kept in order and told to the run that goes on, so that a turn that starts or
/// ends, or the exit of the program, is the new run's and not lost with the run that is over.
pub(super) struct Current<R = Facts>(Mutex<Where<R>>);

enum Where<R> {
    Run(Arc<R>),
    /// What was heard, by the run that it is for: the first is for the run that is being made, each later one for the run of a clear that
    /// was typed before that run began.
    Held(Vec<Vec<Seen>>),
}

impl<R: RunRecord + Send + Sync + 'static> Current<R> {
    pub(super) fn new(facts: Arc<R>) -> Current<R> {
        Current(Mutex::new(Where::Run(facts)))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Where<R>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on what is heard is kept for the run that goes on. The run that was current, the first time; none when it is held
    /// already: a second clear before the first one's run has begun is a run of its own, and what is heard after it is kept apart.
    pub(super) fn hold(&self) -> Option<Arc<R>> {
        let mut state = self.state();
        match &mut *state {
            Where::Held(batches) => {
                batches.push(Vec::new());
                None
            }
            Where::Run(old) => {
                let old = Arc::clone(old);
                *state = Where::Held(vec![Vec::new()]);
                Some(old)
            }
        }
    }

    /// Held, if nobody held it yet: the take-over of a clear whose hook did not.
    pub(super) fn ensure_held(&self) {
        let mut state = self.state();
        if let Where::Run(_) = &*state {
            *state = Where::Held(vec![Vec::new()]);
        }
    }

    /// What was kept for the run that is made is told to `next`, in order, and what comes after it goes there directly, unless another
    /// clear is waiting: then it is kept for that run. The first refusal is handed on, after everything has been told.
    pub(super) async fn release(&self, next: Arc<R>) -> Result<(), RecordError> {
        let mut first = Ok(());
        loop {
            // Whether this is the last that is told, and what is told now.
            let (batch, last) = {
                let mut state = self.state();
                match &mut *state {
                    Where::Held(batches) if batches.len() > 1 => (batches.remove(0), true),
                    Where::Held(batches) if !batches[0].is_empty() => {
                        (std::mem::take(&mut batches[0]), false)
                    }
                    _ => {
                        *state = Where::Run(Arc::clone(&next));
                        return first;
                    }
                }
            };
            for seen in batch {
                if let Err(e) = next.tell(seen).await {
                    first = first.and(Err(e));
                }
            }
            if last {
                return first;
            }
        }
    }
}

impl<R: RunRecord + Send + Sync + 'static> RunRecord for Current<R> {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        let facts = match &mut *self.state() {
            Where::Run(facts) => Arc::clone(facts),
            Where::Held(batches) => {
                if let Some(last) = batches.last_mut() {
                    last.push(seen);
                }
                return Box::pin(async { Ok(()) });
            }
        };
        Box::pin(async move { facts.tell(seen).await })
    }
}

/// What the clear needs before the run that goes on has begun, and what the program's hook has done of it already: the lock of the new
/// session's place is held before the run before is told that it is over (the daemon looks at that lock for the run that goes on, and
/// a free lock reads as a runner that is lost), and then the run before ends as cleared, which is on record before the hook is answered.
pub(super) struct Handover {
    places: Places,
    fs: Arc<dyn Fs>,
    moments: Arc<dyn Moments>,
    /// The lock that the hook took, for the run that goes on.
    taken: Mutex<Option<(String, worker_ports::Held)>>,
}

impl Handover {
    pub(super) fn of(host: &Host<'_>) -> Handover {
        Handover {
            places: host.places.clone(),
            fs: Arc::clone(&host.fs),
            moments: Arc::clone(&host.seams.moments),
            taken: Mutex::new(None),
        }
    }

    fn lock_for(&self, run: &str) -> Result<worker_ports::Held, Failure> {
        let worker = held::place_of(worker_rules::session_of(run));
        let locks = worker_host::FileLocks::new(self.places.clone(), Arc::clone(&self.fs))
            .with_moments(Arc::clone(&self.moments));
        let lock = locks.take(&worker).map_err(boxed)?;
        held::record(&self.fs, &self.places, &worker, run)
            .map_err(|e| failed("what the runner says of itself", e))?;
        Ok(lock)
    }

    /// The lock for `run`: the one that the hook took, or one taken now.
    fn lock(&self, run: &str) -> Result<worker_ports::Held, Failure> {
        let taken = self
            .taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match taken {
            Some((named, lock)) if named == run => Ok(lock),
            _ => self.lock_for(run),
        }
    }

    /// The program's hook reported a clear into `conversation` in `old`: the lock of the run that goes on is taken, and `old` ends as
    /// cleared, on this thread. What cannot be done here is done again, under the same ids, by [`take_over`]. A clear that `old` is
    /// beyond already (the hook tried again with the same call) is a [`Cleared::Repeat`]: the lock of this second try is let go.
    pub(super) fn clear(
        &self,
        runtime: &tokio::runtime::Handle,
        old: &Facts,
        conversation: &str,
    ) -> Cleared {
        let Some((_, next)) = successor(old.run()) else {
            return Cleared::Failed;
        };
        let Ok(lock) = self.lock_for(&next) else {
            return Cleared::Failed;
        };
        match runtime.block_on(old.cleared_into(&next, conversation)) {
            Ok(true) => {
                *self.taken.lock().unwrap_or_else(PoisonError::into_inner) = Some((next, lock));
                Cleared::Ended
            }
            Ok(false) => {
                // This telling makes no run: what it wrote of itself for the session after this one names a run that no runner serves, and
                // is taken away while its lock is held, so that nobody reads it as a runner that took the lock.
                let worker = held::place_of(worker_rules::session_of(&next));
                if let Ok(file) = self.places.runner_process(&worker) {
                    let _ = self.fs.remove_file(&file);
                }
                Cleared::Repeat
            }
            Err(_) => {
                *self.taken.lock().unwrap_or_else(PoisonError::into_inner) = Some((next, lock));
                Cleared::Failed
            }
        }
    }
}

/// What came of the program's report of a clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cleared {
    /// The run before ended as cleared.
    Ended,
    /// The run is in that conversation already: the clear was told before.
    Repeat,
    /// It could not be done here: the take-over does it again.
    Failed,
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
    pub(super) handover: Arc<Handover>,
    pub(super) door: Arc<RunDoor>,
    /// What answers the hooks that ask for guidance: the run that goes on has its own.
    pub(super) guides: Arc<super::guide::Guides>,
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
async fn driving_of(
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
    super::run_life::watch_the_terminal(&facts, params);
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&opened.app)),
        Arc::clone(&facts),
        Arc::clone(&host.seams.clock),
        params.ask_wait,
        Arc::new(super::run_life::RecordedAskTime {
            opened: Arc::clone(opened),
            run: run.clone(),
        }),
        tokio::runtime::Handle::current(),
    ));
    let (mut launch, _) = old_run_launch(from).await?;
    launch.run.clone_from(run);
    launch.conversation = conversation.to_string();
    launch.request = String::new();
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
    let _ = hold.set(Arc::clone(&driving));
    let _ = act.set(Arc::clone(&driving));
    Ok(NextRun {
        facts,
        desk,
        driving,
        launch,
    })
}

/// What the run that is cleared was launched with, and the conversation that the program had then, both from the run's own record: the
/// launch of its start, and the conversation that its agent said it was in (or the one it was taken over in, or the one it was launched
/// to resume). The reactor keeps neither.
async fn old_run_launch(from: &Life) -> Result<(words_v2::domain::Launch, String), Failure> {
    let events = from.opened.events(&from.params.run).await?;
    let begun = events
        .iter()
        .find_map(|e| match e {
            run_v2::domain::RunEvent::RunBegun(b) => Some(b.clone()),
            _ => None,
        })
        .ok_or_else(|| failed("a typed clear", "the run that was cleared had no launch"))?;
    let said = events.iter().rev().find_map(|e| match e {
        run_v2::domain::RunEvent::AgentStarted(a) if !a.conversation.is_empty() => {
            Some(a.conversation.clone())
        }
        _ => None,
    });
    let old = said.unwrap_or_else(|| {
        if begun.took_over.conversation.is_empty() {
            begun.launch.conversation.clone()
        } else {
            begun.took_over.conversation.clone()
        }
    });
    Ok((begun.launch, old))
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

/// Whether the record of the run `from` says that it ended as cleared and goes on as `run`.
async fn went_on_as(from: &Life, run: &str) -> Result<bool, Failure> {
    let events = from.opened.events(&from.params.run).await?;
    Ok(events
        .iter()
        .any(|e| matches!(e, run_v2::domain::RunEvent::RunEnded(ended) if ended.goes_on_as == run)))
}

/// A hang-up or a terminate that was heard while the run that goes on was being made was meant for the agent, which is there still: it is
/// ended and waited for, and only then is the run recorded as over.
async fn end_if_signalled(
    shared: &Shared,
    driving: &Driving,
    facts: &Facts,
) -> Result<(), Failure> {
    if shared
        .signalled
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_none()
    {
        return Ok(());
    }
    driving
        .end_and_wait(words_v2::domain::Ending::Stopped)
        .await;
    facts
        .end_now(words_v2::domain::Ending::Stopped)
        .await
        .map_err(|e| failed("the end of the run that goes on", e))
}

/// Whether the clear into `conversation` was told before: `from` is in that conversation already. Then what was kept since the second
/// telling is `from`'s, and the guide is the one that is.
async fn told_before(
    shared: &Shared,
    from: &Life,
    conversation: &ConversationId,
) -> Result<bool, Failure> {
    if old_run_launch(from).await?.1 != conversation.to_string() {
        return Ok(false);
    }
    let _ = shared.current.release(Arc::clone(&from.facts)).await;
    shared.guides.unhold();
    Ok(true)
}

/// The run that goes on begins, in the process and the conversation of the agent that is there.
async fn begin_the_run(
    from: &Life,
    opened: &Opened,
    launch: Launch,
    (conversation, process): (&ConversationId, &Process),
) -> Result<(), Failure> {
    let run = launch.run.clone();
    // What the old run was launched to go on with and what its agent said it was in: from the old run's own record.
    let (_, old_conversation) = old_run_launch(from).await?;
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
            // What the old run was launched to go on with; the program's id that it was started with is in the old run's own record,
            // which the successor does not read yet.
            old_conversation,
        })
        .send_with(
            angzarr_embedded::SendOptions::new(Uuid::from_bytes(*id.as_bytes()))
                .within(std::time::Duration::from_secs(10)),
        )
        .await
        .map(drop)
        .map_err(|e| failed("the run that goes on", e))
}

/// The run `from` ends as cleared, and its successor begins in this process with the agent that is there.
pub(super) async fn take_over(
    host: &Host<'_>,
    shared: &Shared,
    from: &Life,
    (conversation, process): (ConversationId, Process),
) -> Result<Option<Life>, Failure> {
    // The clear that the program's hook told twice: `from` is in this conversation already (the run that went on is `from`), so there is
    // nothing to make. What was kept since the second telling is `from`'s, and the guide is the one that is.
    if told_before(shared, from, &conversation).await? {
        return Ok(None);
    }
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
    // The lock is held before the run before is told, and that is told on the hook's own thread already when she typed this clear.
    let lock = shared.handover.lock(&run)?;
    // Held already when the program's hook recorded the clear; held here for a clear that came before the run before had begun.
    shared.current.ensure_held();
    from.facts
        .cleared_into(&run, &conversation.to_string())
        .await
        .map_err(|e| failed("the end of the run that was cleared", e))?;
    // A run that ended some other way first (a stop that came before the clear was heard) has no run that goes on.
    if !went_on_as(from, &run).await? {
        let _ = shared.current.release(Arc::clone(&from.facts)).await;
        return Ok(None);
    }
    host.seams.moments.reached(CLEARED);
    wait_for_the_key(host, &params.record).await;
    let hold = Cell::default();
    let act = Cell::default();
    let acting = Arc::clone(&act);
    // The run that goes on has a log of its own, beside its own store; what the runner says from here on goes there.
    let log = super::record::RunLog::of_run(&host.fs, host.places, &params.worker(), &run);
    log.current();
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
            &log,
        )
        .await?,
    );
    let NextRun {
        facts,
        desk,
        driving,
        launch,
    } = driving_of(host, from, &params, &opened, (&hold, &act), &conversation).await?;
    shared.door.switch(desk);
    shared.guides.switch(Arc::new(super::guide::Guide::new(
        Arc::clone(&opened),
        Arc::clone(&facts),
        crate::asked::Where::of(&host.fs, host.env, host.places.root()),
    )));
    *shared.target.lock().unwrap_or_else(PoisonError::into_inner) = Target {
        app: Arc::clone(&opened.app),
        run: run.clone(),
        driving: Arc::clone(&driving),
    };
    begin_the_run(from, &opened, launch, (&conversation, &process)).await?;
    // What the agent did while the run was being made is the new run's, and told to it first.
    shared
        .current
        .release(Arc::clone(&facts))
        .await
        .map_err(|e| failed("what the agent did while the clear was made", e))?;
    end_if_signalled(shared, &driving, &facts).await?;
    let asks = Arc::new(GrpcAsks::for_session(
        Arc::clone(&host.fs),
        params.record.clone(),
        params.session.clone(),
    ));
    Ok(Some(Life {
        params,
        opened,
        facts,
        driving,
        asks,
        _lock: Some(lock),
    }))
}

#[cfg(test)]
#[path = "take_over.test.rs"]
mod tests;
