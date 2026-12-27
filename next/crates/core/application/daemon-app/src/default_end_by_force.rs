//! DefaultEndByForce: a stop that was not confirmed in time. The runner is ended (its process, by number and start: one that has
//! the number and is another process is left alone), then its agent as a leftover. A run that has ended needs nothing. The work is
//! done by a task; its result arrives as the lock of the runner being freed, which the watcher sees.

use seat::domain::StopOverdue;
use seat_runner::Leftovers;

use crate::domain::*;
use crate::work::{seat_of, Work};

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

/// Ends the runner of `run` if its lock says it lives, then the agent that it left, then says the run is gone if nobody else did.
pub fn end(work: Work, run: String, pid: Option<u32>) {
    let grace = work.stop_wait();
    tokio::spawn(async move {
        let seat = Work::name(seat_of(&run));
        let blocking = work.clone();
        let name = seat.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let outside = &blocking.outside;
            // A lock that is free says that no runner is there to end, whatever number the record has.
            let lives = outside.locks.is_held(&name).unwrap_or(false);
            if let (true, Some(pid)) = (lives, pid) {
                match outside.ending.identify(pid) {
                    Ok(process) => {
                        if let Err(why) = outside.ending.end(&process, grace) {
                            blocking.log("a runner could not be ended", why);
                        }
                    }
                    Err(why) => blocking.log("a runner could not be identified", why),
                }
            }
            let leftovers = Leftovers::new(outside.running.clone(), outside.ending.clone());
            if let Err(why) = leftovers.end_all(&outside.layout.seat_home(&name), grace) {
                blocking.log("an agent that a runner left could not be ended", why);
            }
        })
        .await;
        work.runner_gone(&run).await;
    });
}

impl EndByForce for DefaultEndByForce {
    async fn stop_overdue_verdict(
        &self,
        event: &StopOverdue,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<EndByForceSends>>, Bug> {
        let work = self.work()?;
        let lives = !work
            .facts(seat_of(&event.run))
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
            .facts(seat_of(&event.run))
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
