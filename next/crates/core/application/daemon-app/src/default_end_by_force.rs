//! DefaultEndByForce: a stop that was not confirmed in time. The runner is ended (its process, by number and start: one that has
//! the number and is another process is left alone), then its agent as a leftover. A run that has ended needs nothing. The work is
//! done by a task; its result arrives as the lock of the runner being freed, which the watcher sees.

use std::sync::Arc;
use std::time::Duration;

use worker::domain::StopOverdue;
use worker_ports::WorkerName;
use worker_runner::Leftovers;

use crate::domain::*;
use crate::work::{worker_of, Work};

#[derive(Clone, Default)]
pub struct DefaultEndByForce {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<EndByForceSends> {
    Outputs::new()
}

impl DefaultEndByForce {
    fn work(&self) -> Result<&Work, Bug> {
        self.work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))
    }
}

/// How long after a failed end it is tried again.
const TRY_AGAIN: Duration = Duration::from_secs(1);

/// Ends the runner of `run` if its lock says it lives, then the agent that it left, and says the run is gone if nobody else did:
/// only when all of it was ended. What could not be ended is told in the log and tried again, until the run's end is recorded
/// (by the lock, or by a try that went well).
pub fn end(work: Work, run: String, pid: Option<u32>) {
    let grace = work.stop_wait();
    tokio::spawn(async move {
        let worker = Work::name(worker_of(&run));
        loop {
            let (blocking, name) = (work.clone(), worker.clone());
            let went_well =
                tokio::task::spawn_blocking(move || end_once(&blocking, &name, pid, grace))
                    .await
                    .unwrap_or(false);
            if went_well {
                work.runner_gone(&run).await;
                return;
            }
            match work.facts(worker_of(&run)).await {
                Ok(facts) if facts.ended.contains(&run) => return,
                _ => {}
            }
            let clock = Arc::clone(&work.outside.clock);
            let now = clock.now();
            clock
                .sleep_until(now.checked_add(TRY_AGAIN).unwrap_or(now))
                .await;
        }
    });
}

/// One try at ending the runner and what it left; whether all of it was ended.
fn end_once(work: &Work, worker: &WorkerName, pid: Option<u32>, grace: Duration) -> bool {
    let outside = &work.outside;
    let mut well = true;
    // A lock that is free says that no runner is there to end, whatever number the record has.
    let lives = outside.locks.is_held(worker).unwrap_or(false);
    if let (true, Some(pid)) = (lives, pid) {
        match outside.ending.identify(pid) {
            Ok(process) => {
                if let Err(why) = outside.ending.end(&process, grace) {
                    work.log("a runner could not be ended", why);
                    well = false;
                }
            }
            Err(why) => {
                work.log("a runner could not be identified", why);
                well = false;
            }
        }
    }
    let leftovers = Leftovers::new(outside.running.clone(), outside.ending.clone());
    if let Err(why) = leftovers.end_all(&outside.layout.worker_home(worker), grace) {
        work.log("an agent that a runner left could not be ended", why);
        well = false;
    }
    well
}

impl EndByForce for DefaultEndByForce {
    async fn stop_overdue_verdict(
        &self,
        event: &StopOverdue,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<EndByForceSends>>, Bug> {
        let work = self.work()?;
        let lives = !work
            .facts(worker_of(&event.run))
            .await?
            .ended
            .contains(&event.run);
        Ok(match lives {
            true => Verdict::Deliver,
            false => Verdict::Skip(nothing()),
        })
    }

    async fn stop_overdue(
        &self,
        event: &StopOverdue,
        _: &ReactorContext,
    ) -> Result<Outputs<EndByForceSends>, Bug> {
        let work = self.work()?;
        let pid = work
            .facts(worker_of(&event.run))
            .await?
            .connected
            .get(&event.run)
            .copied();
        end(work.clone(), event.run.clone(), pid);
        Ok(nothing())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<EndByForceSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<EndByForceSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
