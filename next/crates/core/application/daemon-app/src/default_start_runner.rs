//! DefaultStartRunner: a child's run is wished, and its runner is started. The verdict is asked before every act, a second try
//! included, and recognises work half done: a terminal worker's run is started by the person's own process; a run whose runner
//! reported itself, or is running now, or was started by this process already, or has ended, is not started again.

use worker::domain::{RecordRunEnded, RunWished, WorkerRoot};
use worker_ports::{Moment, RunId};

use crate::domain::*;
use crate::work::{worker_of, Work};

/// Reached when a runner is about to be started: a scenario holds it there.
pub const STARTING: Moment = Moment::new("runner-starting");

/// Reached when it was started and nothing else is known of it.
pub const STARTED: Moment = Moment::new("runner-started");

#[derive(Clone, Default)]
pub struct DefaultStartRunner {
    pub work: Option<Work>,
}

impl DefaultStartRunner {
    fn work(&self) -> Result<&Work, Bug> {
        self.work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))
    }

    /// Waits, on a task, for the worker's lock to be free, and then starts the run's runner if it is still to be started. The task is in
    /// this process's memory: a daemon that dies meanwhile has it done again by `recover`, which calls this for a run that has no runner.
    pub fn start_when_free(&self, work: &Work, run: &str) {
        let (this, work, run) = (self.clone(), work.clone(), run.to_owned());
        tokio::spawn(async move {
            let locks = work.outside.locks.clone();
            let waiting = Work::name(worker_of(&run));
            let _ = tokio::task::spawn_blocking(move || locks.wait_until_free(&waiting)).await;
            match this.reason(&work, &run).await {
                Ok(None) => {
                    if let Some(fact) = start(&work, &run) {
                        work.tell_could_not_start(&run, &fact.detail).await;
                    }
                }
                Ok(Some(_)) => {}
                Err(why) => work.log("a wish that waited for the lock could not be judged", why),
            }
        });
    }

    /// Why a run's runner is not started by the daemon, or `None` when it is. A lock that is held is no reason: the runner of the run
    /// before may have a moment more to end, and the wish waits for it ([`DefaultStartRunner::start_when_free`]).
    async fn reason(&self, work: &Work, run: &str) -> Result<Option<&'static str>, Bug> {
        let worker = worker_of(run);
        // A record that cannot be read is no worker of a person's: the reaction is told again, not skipped.
        let facts = work.facts(worker).await?;
        Ok(match () {
            () if !facts.child => Some("terminal"),
            () if facts.ended.contains(run) => Some("ended"),
            () if facts.was_connected(run) => Some("connected"),
            () if facts.closed || facts.closing => Some("closing"),
            () => None,
        })
    }
}

fn nothing() -> Outputs<StartRunnerSends> {
    Outputs::new()
}

impl StartRunner for DefaultStartRunner {
    async fn run_wished_verdict(
        &self,
        event: &RunWished,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartRunnerSends>>, Bug> {
        let work = self.work()?;
        // The run's key comes first, whoever starts the runner (the person's own process does, for a terminal's run): a runner that
        // starts before it finds nothing and asks again. What ended or is closing needs none. A key that cannot be made holds the
        // event, to be told again.
        let facts = work.facts(worker_of(&event.run)).await?;
        if !facts.ended.contains(&event.run) && !facts.closed {
            work.outside
                .door
                .ensure_key(worker_of(&event.run), &event.run)
                .map_err(|e| {
                    work.log("the key of a run could not be made", e);
                    Bug::new("the key of a run could not be made")
                })?;
            // The run may have ended between the look and the key: its end found no key to take, so the one just made goes again.
            if work
                .facts(worker_of(&event.run))
                .await?
                .ended
                .contains(&event.run)
            {
                work.outside.door.revoke(&event.run);
            }
        }
        Ok(match self.reason(work, &event.run).await? {
            Some(_) => Verdict::Skip(nothing()),
            None => Verdict::Deliver,
        })
    }

    async fn run_wished(
        &self,
        event: &RunWished,
        ctx: &ReactorContext,
    ) -> Result<Outputs<StartRunnerSends>, Bug> {
        let work = self.work()?;
        if !work.first_start(&event.run) {
            return Ok(nothing());
        }
        let worker_name = Work::name(worker_of(&event.run));
        if work.outside.locks.is_held(&worker_name).unwrap_or(false) {
            // Not on this reaction: the lock is waited for on a task, and the wish is judged again when it is free.
            self.start_when_free(work, &event.run);
            return Ok(nothing());
        }
        Ok(match start(work, &event.run) {
            None => nothing(),
            Some(fact) => Outputs::new().send_to(WorkerRoot::of(ctx.source_root().clone()), fact),
        })
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartRunnerSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartRunnerSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}

/// The runner of `run` started; the fact that it could not be, when it could not.
fn start(work: &Work, run: &str) -> Option<RecordRunEnded> {
    let (worker, id) = (Work::name(worker_of(run)), RunId::from(run));
    work.outside.moments.reached(STARTING);
    match work.outside.runners.start(&worker, &id) {
        Ok(exited) => {
            work.outside.moments.reached(STARTED);
            // The runner's process is the daemon's child until it exits: if it ends before it ever reported itself, nobody
            // holds its lock to be seen by, and this is how its loss is known.
            let (watch, run) = (work.clone(), run.to_owned());
            tokio::spawn(async move {
                exited.await;
                // A second runner exits at once when the first holds the lock: whoever holds it is the runner of this run, and
                // its loss is seen by the lock. Only a lock that is free says that nobody lives.
                let worker = Work::name(worker_of(&run));
                let held = watch.outside.locks.is_held(&worker).unwrap_or(true);
                match watch.facts(worker_of(&run)).await {
                    Ok(facts)
                        if !held && !facts.was_connected(&run) && !facts.ended.contains(&run) =>
                    {
                        watch.runner_gone(&run).await;
                    }
                    Ok(_) => {}
                    Err(why) => watch.log("a runner that exited could not be judged", why),
                }
            });
            None
        }
        Err(failed) => Some(work.could_not_start(run, &failed.why)),
    }
}
