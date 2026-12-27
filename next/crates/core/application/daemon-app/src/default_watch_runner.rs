//! DefaultWatchRunner: a runner has reported itself. Its lock is waited for, which the system frees the moment its process ends,
//! however it went: nothing polls. When the lock is free and the run's end was not recorded, the runner is gone. A lock that the
//! next runner took is not a gone one: the run asked about is judged by its own end. What was set aside for the seat meanwhile
//! (a message to a runner that did not answer) is put back.

use angzarr_embedded::angzarr_proto_transport_distributed::v1::replay_dead_letters_request::Which;
use seat::domain::RunnerConnected;

use crate::domain::*;
use crate::shop::cover;
use crate::work::{seat_of, Work};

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
        let seat = Work::name(seat_of(&run));
        let locks = work.outside.locks.clone();
        let waited = tokio::task::spawn_blocking(move || locks.wait_until_free(&seat)).await;
        work.unwatch(&run);
        if !matches!(waited, Ok(Ok(()))) {
            return;
        }
        if let Some(facts) = work.facts(seat_of(&run)).await {
            if !facts.ended.contains(&run) {
                work.runner_gone(&run).await;
            }
        }
    });
}

/// Puts back what was set aside for this seat: a message or a stop that found its runner away.
pub fn put_back(work: &Work, seat: &str) {
    let Some(shop) = work.handle.shop() else {
        return;
    };
    let cover = cover(seat);
    tokio::spawn(async move {
        if let Ok(mut back) = shop.put_back(&(), Some(Which::Stream(cover))).await {
            while back.next().await.is_some() {}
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
            .facts(seat_of(&event.run))
            .await
            .is_some_and(|facts| facts.ended.contains(&event.run));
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
        put_back(work, seat_of(&event.run));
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
