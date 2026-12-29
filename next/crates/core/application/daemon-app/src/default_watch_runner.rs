//! DefaultWatchRunner: a runner has reported itself. Its lock is waited for, which the system frees the moment its process ends,
//! however it went: nothing polls. When the lock is free and the run's end was not recorded, the runner is gone. A lock that the
//! next runner took is not a gone one: the run asked about is judged by its own end. A message to a runner that is away is held by
//! angzarr and sent by itself when the runner is back: nothing is put back here.

use worker::domain::RunnerConnected;

use crate::domain::*;
use crate::work::{worker_of, Work};

#[derive(Clone, Default)]
pub struct DefaultWatchRunner {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<WatchRunnerSends> {
    Outputs::new()
}

impl DefaultWatchRunner {
    fn work(&self) -> Result<&Work, Bug> {
        self.work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))
    }
}

/// Waits for the lock of `run`'s runner, then says it is gone if its end was not recorded. Not a reaction: a task.
pub fn watch(work: &Work, run: String) {
    if !work.first_watch(&run) {
        return;
    }
    let work = work.clone();
    tokio::spawn(async move {
        let worker = Work::name(worker_of(&run));
        let locks = work.outside.locks.clone();
        let waited = tokio::task::spawn_blocking(move || locks.wait_until_free(&worker)).await;
        work.unwatch(&run);
        if !matches!(waited, Ok(Ok(()))) {
            return;
        }
        match work.facts(worker_of(&run)).await {
            Ok(facts) if !facts.ended.contains(&run) => work.runner_gone(&run).await,
            Ok(_) => {}
            Err(why) => work.log("a runner whose lock was freed could not be judged", why),
        }
    });
}

impl WatchRunner for DefaultWatchRunner {
    async fn runner_connected_verdict(
        &self,
        event: &RunnerConnected,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<WatchRunnerSends>>, Bug> {
        let work = self.work()?;
        let ended = work
            .facts(worker_of(&event.run))
            .await?
            .ended
            .contains(&event.run);
        Ok(match ended {
            true => Verdict::Skip(nothing()),
            false => Verdict::Deliver,
        })
    }

    async fn runner_connected(
        &self,
        event: &RunnerConnected,
        _: &ReactorContext,
    ) -> Result<Outputs<WatchRunnerSends>, Bug> {
        let work = self.work()?;
        watch(work, event.run.clone());
        Ok(nothing())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<WatchRunnerSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<WatchRunnerSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}

#[cfg(test)]
mod catch_up_tests {
    /// Everything the daemon catches up at a start: its reactors, the alarms' policy and the three projectors.
    #[test]
    fn the_daemon_catches_up_each_of_its_handlers_and_no_aggregate() {
        let components = crate::components();
        assert_eq!(components.len(), 14, "{components:?}");
        for name in [
            "policy-worker-alarms",
            "projector-worker-list",
            "reactor-title",
        ] {
            assert!(components.contains(&name), "{name} in {components:?}");
        }
        assert!(!components.contains(&"worker"), "{components:?}");
    }
}
