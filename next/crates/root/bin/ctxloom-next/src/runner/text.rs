//! Telling the daemon the text of the turn that runs: a task of the runner that sends what the daemon lacks whenever the tail
//! grows or the daemon says it is back. What it cannot tell stays in the run's record, which is the text's own place.

use std::sync::Arc;
use std::time::Duration;

use runner_app::tail::{tell, Held, Tail};
use runner_wire_nats::NatsAsks;

use super::notices::Listener;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// How long the last telling at the end of a run may take: a daemon that is away is not waited for.
const LAST_TELLING: Duration = Duration::from_secs(3);

/// The task that tells, and the way to end it.
pub struct Telling {
    stop: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Telling {
    /// Starts telling as `worker`.
    pub async fn start(
        nats: &async_nats::Client,
        worker: &str,
        tail: Arc<Tail>,
        mut hearing: Listener,
    ) -> Option<Telling> {
        let asks = NatsAsks::new(nats.clone(), worker.to_owned());
        let stop = Arc::new(Notify::new());
        let ending = Arc::clone(&stop);
        let mut changes = tail.changes();
        let task = tokio::spawn(async move {
            let mut held = Held::default();
            loop {
                // A refusal or an absent daemon leaves it unsent: the next growth of the tail, or the daemon's notice, tells it.
                let _ = tell(&asks, &tail, &mut held).await;
                tokio::select! {
                    changed = changes.changed() => if changed.is_err() { return },
                    notice = hearing.next() => {
                        if notice.is_none() { return }
                        held.forget();
                    }
                    () = ending.notified() => {
                        let _ = tokio::time::timeout(LAST_TELLING, tell(&asks, &tail, &mut held)).await;
                        return;
                    }
                }
            }
        });
        Some(Telling { stop, task })
    }

    /// Tells once more and ends.
    pub async fn finish(self) {
        self.stop.notify_one();
        let _ = self.task.await;
    }
}
