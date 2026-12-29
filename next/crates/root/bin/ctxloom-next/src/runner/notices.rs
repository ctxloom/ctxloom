//! The one listener of the runner for the daemon's notices: "the daemon serves, protocol N". There is no subject that the daemon announces
//! on any more: the runner finds out that its daemon is another, or is back, from the record of its run's door, which the daemon writes
//! anew at each start (another port, another certificate), and asks the new one its protocol. One watch, made once when the runner has
//! its door; every part of the runner that wants the notices (the asks, the text of the turn, the protocol watch) has a [`Listener`] of its
//! own from it. A listener is told of a notice that came after the runner began, also when the part began later: there is no gap between
//! subscriptions in which one can be missed, and no part hands a notice on to another. What the listeners share is the one state that the
//! watching task writes: how many notices came, and the protocol of the last.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use runner_wire::RunnerAsks;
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
    /// Looks at `record` for a daemon that is another, and asks it by `asks`: a notice is the answer.
    pub fn start(asks: Arc<dyn RunnerAsks>, fs: Arc<dyn Fs>, record: PathBuf) -> Notices {
        let (told, first) = watch::channel(Heard::default());
        let task = tokio::spawn(keep(asks, fs, record, told));
        Notices {
            first,
            task: Some(task),
        }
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

/// How often the record of the door is looked at for a daemon that is another. [inferred] A second: a read of a small file.
const LOOK: Duration = Duration::from_secs(1);

/// What the record says now, as bytes: a new one means another daemon.
fn record_now(fs: &dyn Fs, record: &std::path::Path) -> Option<Vec<u8>> {
    fs.read(record).ok()
}

async fn keep(
    asks: Arc<dyn RunnerAsks>,
    fs: Arc<dyn Fs>,
    record: PathBuf,
    told: watch::Sender<Heard>,
) {
    let mut served: Option<Vec<u8>> = None;
    loop {
        // A record that was not seen before is a daemon that was not asked yet: asked its protocol until it answers; one that
        // does not answer is looked for again at the next look, from the record as it is then.
        if let Some(now) =
            record_now(fs.as_ref(), &record).filter(|now| served.as_ref() != Some(now))
        {
            if let Ok(protocol) = asks.daemon_protocol().await {
                told.send_modify(|heard| {
                    heard.count += 1;
                    heard.protocol = protocol;
                });
                served = Some(now);
            }
        }
        if told.is_closed() {
            return;
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
#[path = "notices.test.rs"]
mod tests;
