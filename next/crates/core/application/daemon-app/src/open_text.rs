//! The text of the latest turn of each seat, as its runner told it: the daemon's copy in memory of what the run's record holds, so that a
//! watcher can be given a turn's text while it is written. Never stored: a daemon that restarts holds none until its runners tell it
//! again, and a finished turn is the transcript's. One entry for each seat, no larger than the run records pieces.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use tokio::sync::watch;

/// The latest turn's text of a seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub run: String,
    pub turn: u32,
    pub text: String,
}

/// What each seat's runner has told of its turn, and when it changes.
#[derive(Debug)]
pub struct OpenTexts {
    seats: Mutex<BTreeMap<String, Open>>,
    changed: watch::Sender<u64>,
}

impl Default for OpenTexts {
    fn default() -> Self {
        Self {
            seats: Mutex::new(BTreeMap::new()),
            changed: watch::channel(0).0,
        }
    }
}

impl OpenTexts {
    /// What the runner of `seat` tells: `text` begins at byte `offset` of the turn `turn` of `run`. A turn that is later than the one held
    /// replaces it; text that is already held, or that leaves a gap, adds nothing. What is held after it is the answer.
    pub fn tell(&self, seat: &str, run: &str, turn: u32, offset: u64, text: &str) -> Open {
        let mut seats = self.seats.lock().unwrap_or_else(PoisonError::into_inner);
        let held = seats.entry(seat.to_owned()).or_insert_with(|| Open {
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
        drop(seats);
        if grew {
            self.changed.send_modify(|n| *n += 1);
        }
        answer
    }

    /// What is held for `seat`.
    pub fn of(&self, seat: &str) -> Option<Open> {
        self.seats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(seat)
            .cloned()
    }

    /// The text of `run` goes: its turns are in the transcript, or are the record's to supply when its runner is gone. What another
    /// run of the seat told since stays.
    pub fn forget_run(&self, seat: &str, run: &str) {
        let mut seats = self.seats.lock().unwrap_or_else(PoisonError::into_inner);
        if seats.get(seat).is_some_and(|held| held.run == run) {
            seats.remove(seat);
        }
        drop(seats);
        self.news();
    }

    /// The seat is closed: nothing of it is held.
    pub fn forget(&self, seat: &str) {
        self.seats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(seat);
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
