//! DefaultStartRunner: a child's run is wished, and its runner is started. The verdict is asked before every act, a second try
//! included, and recognises work half done: a terminal seat's run is started by the person's own process; a run whose runner
//! reported itself, or is running now, or was started by this process already, or has ended, is not started again.

use seat::domain::{RecordRunEnded, RunWished, SeatRoot};
use seat_ports::{Moment, RunId};

use crate::domain::*;
use crate::work::{seat_of, Work};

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

    /// Why a run's runner is not started by the daemon, or `None` when it is.
    async fn reason(&self, work: &Work, run: &str) -> Result<Option<&'static str>, Bug> {
        let seat = seat_of(run);
        // A record that cannot be read is no seat of a person's: the reaction is told again, not skipped.
        let facts = work.facts(seat).await?;
        let held = work
            .outside
            .locks
            .is_held(&Work::name(seat))
            .unwrap_or(false);
        Ok(match () {
            () if !facts.child => Some("terminal"),
            () if facts.ended.contains(run) => Some("ended"),
            () if facts.was_connected(run) => Some("connected"),
            () if facts.closed || facts.closing => Some("closing"),
            () if held => Some("lock-held"),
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
        let (seat, run) = (
            Work::name(seat_of(&event.run)),
            RunId::from(event.run.as_str()),
        );
        work.outside.moments.reached(STARTING);
        match work.outside.runners.start(&seat, &run) {
            Ok(exited) => {
                work.outside.moments.reached(STARTED);
                // The runner's process is the daemon's child until it exits: if it ends before it ever reported itself, nobody
                // holds its lock to be seen by, and this is how its loss is known.
                let (watch, run) = (work.clone(), event.run.clone());
                tokio::spawn(async move {
                    exited.await;
                    // A second runner exits at once when the first holds the lock: whoever holds it is the runner of this run, and
                    // its loss is seen by the lock. Only a lock that is free says that nobody lives.
                    let seat = Work::name(seat_of(&run));
                    let held = watch.outside.locks.is_held(&seat).unwrap_or(true);
                    match watch.facts(seat_of(&run)).await {
                        Ok(facts)
                            if !held
                                && !facts.was_connected(&run)
                                && !facts.ended.contains(&run) =>
                        {
                            watch.runner_gone(&run).await;
                        }
                        Ok(_) => {}
                        Err(why) => watch.log("a runner that exited could not be judged", why),
                    }
                });
                Ok(nothing())
            }
            Err(failed) => {
                let fact: RecordRunEnded = work.could_not_start(&event.run, &failed.why);
                Ok(Outputs::new().send_to(SeatRoot::of(ctx.source_root().clone()), fact))
            }
        }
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
