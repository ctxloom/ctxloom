//! The text of the latest turn of each worker, as its runner told it: the daemon's copy in memory of what the run's record holds, so that a
//! watcher can be given a turn's text while it is written. Never stored: a daemon that restarts holds none until its runners tell it
//! again, and a finished turn is the transcript's. One entry for each worker, no larger than the run records pieces.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use tokio::sync::watch;

/// The latest turn's text of a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub run: String,
    pub turn: u32,
    pub text: String,
}

/// What each worker's runner has told of its turn, and when it changes.
#[derive(Debug)]
pub struct OpenTexts {
    workers: Mutex<BTreeMap<String, Open>>,
    changed: watch::Sender<u64>,
}

impl Default for OpenTexts {
    fn default() -> Self {
        Self {
            workers: Mutex::new(BTreeMap::new()),
            changed: watch::channel(0).0,
        }
    }
}

impl OpenTexts {
    /// What the runner of `worker` tells: `text` begins at byte `offset` of the turn `turn` of `run`. A turn that is later than the one held
    /// replaces it; text that is already held, or that leaves a gap, adds nothing. What is held after it is the answer.
    pub fn tell(&self, worker: &str, run: &str, turn: u32, offset: u64, text: &str) -> Open {
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        let held = workers.entry(worker.to_owned()).or_insert_with(|| Open {
            run: String::new(),
            turn: 0,
            text: String::new(),
        });
        let later = held.run != run && !run.is_empty() || (held.run == run && turn > held.turn);
        let mut grew = false;
        if later {
            *held = Open {
                run: run.to_owned(),
                turn,
                text: String::new(),
            };
            grew = true;
        }
        if held.run == run && held.turn == turn {
            let have = held.text.len() as u64;
            if offset <= have {
                if let Some(rest) = usize::try_from(have - offset)
                    .ok()
                    .and_then(|skip| text.get(skip..))
                    .filter(|rest| !rest.is_empty())
                {
                    held.text.push_str(rest);
                    grew = true;
                }
            }
        }
        let answer = held.clone();
        drop(workers);
        if grew {
            self.changed.send_modify(|n| *n += 1);
        }
        answer
    }

    /// What is held for `worker`.
    pub fn of(&self, worker: &str) -> Option<Open> {
        self.workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(worker)
            .cloned()
    }

    /// The text of `run` goes: its turns are in the transcript, or are the record's to supply when its runner is gone. What another
    /// run of the worker told since stays.
    pub fn forget_run(&self, worker: &str, run: &str) {
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        if workers.get(worker).is_some_and(|held| held.run == run) {
            workers.remove(worker);
        }
        drop(workers);
        self.news();
    }

    /// The worker is closed: nothing of it is held.
    pub fn forget(&self, worker: &str) {
        self.workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(worker);
        self.news();
    }

    /// Changes when something is told, and when [`OpenTexts::news`] says so.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Something that a watcher looks at changed (a turn ended): whoever waits looks again.
    pub fn news(&self) {
        self.changed.send_modify(|n| *n += 1);
    }
}

#[cfg(test)]
#[path = "open_text.test.rs"]
mod tests;
