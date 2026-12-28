//! DefaultWatchRunner: a runner has reported itself. Its lock is waited for, which the system frees the moment its process ends,
//! however it went: nothing polls. When the lock is free and the run's end was not recorded, the runner is gone. A lock that the
//! next runner took is not a gone one: the run asked about is judged by its own end. What was set aside for the worker meanwhile
//! (a message to a runner that did not answer) is put back.

use angzarr_embedded::angzarr_proto_transport_distributed::v1::replay_dead_letters_request::Which;
use worker::domain::RunnerConnected;

use crate::domain::*;
use crate::shop::cover;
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

/// The reactors that send to a worker's run: a message or a stop that found its runner away is set aside for one of these. Every
/// reactor of the daemon whose name ends in `-to-run`, read from the generated descriptors.
pub fn to_run() -> Vec<&'static str> {
    crate::descriptors::DESCRIPTORS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| name.ends_with("-to-run"))
        .collect()
}

/// Puts back what was set aside for this worker (see `put_back::put_back`).
pub async fn put_back_worker(work: &Work, worker: &str) {
    let Some(shop) = work.handle.shop() else {
        return;
    };
    for line in put_back::put_back(&shop, Which::Stream(cover(worker))).await {
        work.log("a worker's put-back", line);
    }
}

/// [`put_back_worker`], on a task.
pub fn put_back(work: &Work, worker: &str) {
    let (work, worker) = (work.clone(), worker.to_owned());
    tokio::spawn(async move { put_back_worker(&work, &worker).await });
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
        put_back(work, worker_of(&event.run));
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
mod to_run_tests {
    use super::to_run;

    /// Review of 28 December, finding 8: what is put back for a runner that was away is every reactor that sends to a run, whichever
    /// of them the daemon has. The names are read from the descriptors; this says that none is lost on the way.
    #[test]
    fn the_put_back_names_every_reactor_that_sends_to_a_run() {
        let mut named = to_run();
        named.sort_unstable();
        assert_eq!(
            named,
            [
                "reactor-answer-to-run",
                "reactor-clear-to-run",
                "reactor-post-to-run",
                "reactor-stop-to-run"
            ]
        );
    }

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
