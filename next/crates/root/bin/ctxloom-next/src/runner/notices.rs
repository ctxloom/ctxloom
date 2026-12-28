//! The one listener of the runner for the daemon's notices ("I serve, protocol N"). One subscription, made once when the runner has
//! its bus; every part of the runner that wants the notices (the asks, the put-back of what was set aside, the text of the turn, the
//! protocol watch) has a [`Listener`] of its own from it. A listener is told of a notice that came after the runner began, also when the
//! part began later: there is no gap between subscriptions in which one can be missed, and no part hands a notice on to another.
//! What the listeners share is the one state that the listening task writes: how many notices came, and the protocol of the last.

use runner_wire_nats::{hear, Hearing};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// What was heard since the runner began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// How many notices came. A listener that was busy is told of them once.
    pub count: u64,
    /// The protocol version the last one said.
    pub protocol: u32,
}

/// The subscription, and the task that keeps its state. Ends the task when it is dropped.
pub struct Notices {
    first: watch::Receiver<Heard>,
    task: Option<JoinHandle<()>>,
}

impl Drop for Notices {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// One part's way to the notices.
#[derive(Clone)]
pub struct Listener {
    heard: watch::Receiver<Heard>,
}

impl Listener {
    /// The next notice after the last that this listener saw, waiting for it; none when nothing will come any more.
    pub async fn next(&mut self) -> Option<Heard> {
        self.heard.changed().await.ok()?;
        Some(*self.heard.borrow_and_update())
    }
}

impl Notices {
    /// Listens on `nats`: the subscription is the server's when this returns.
    pub async fn start(nats: &async_nats::Client) -> Result<Notices, runner_wire::AskError> {
        let hearing = hear(nats).await?;
        let (told, first) = watch::channel(Heard::default());
        let task = tokio::spawn(keep(hearing, told));
        Ok(Notices {
            first,
            task: Some(task),
        })
    }

    /// Notices that nothing feeds but the returned sender: for a test of what the listeners see.
    #[cfg(test)]
    pub fn fed() -> (Notices, watch::Sender<Heard>) {
        let (told, first) = watch::channel(Heard::default());
        (Notices { first, task: None }, told)
    }

    /// A listener that is told of every notice since the runner began, which it has not seen.
    pub fn listener(&self) -> Listener {
        Listener {
            heard: self.first.clone(),
        }
    }
}

async fn keep(mut hearing: Hearing, told: watch::Sender<Heard>) {
    while let Some(notice) = hearing.next().await {
        told.send_modify(|heard| {
            heard.count += 1;
            heard.protocol = notice.protocol;
        });
    }
}

#[cfg(test)]
#[path = "notices.test.rs"]
mod tests;
