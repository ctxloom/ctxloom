//! The text of the turn that runs, as the run's record holds it, kept in the runner's memory for the daemon: what the policy has seen
//! of the run's `TextWritten` events, and the telling of it. The record is the text's own place; this is a copy that can be lost
//! (a runner that dies leaves the record, which the daemon reads), so nothing here is stored.

use std::sync::{Mutex, MutexGuard, PoisonError};

use runner_wire::wire::{Text, TextHeld};
use runner_wire::{AskError, RunnerAsks};
use tokio::sync::watch;

/// The most bytes told in one request.
pub const CHUNK: usize = 48 * 1024;

#[derive(Debug, Default)]
struct State {
    run: String,
    turn: u32,
    text: String,
}

/// The latest turn's text that the run recorded as pieces: the turn that runs, or the one that ended last, until another begins.
#[derive(Debug)]
pub struct Tail {
    state: Mutex<State>,
    changed: watch::Sender<u64>,
}

impl Default for Tail {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::default()),
            changed: watch::channel(0).0,
        }
    }
}

impl Tail {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A recorded piece. A piece told again (an event handled twice) adds nothing; a piece of another turn or run begins that one.
    pub fn put(&self, run: &str, turn: u32, offset: u64, text: &str) {
        {
            let mut state = self.state();
            if state.run != run || state.turn != turn {
                if state.run == run && turn < state.turn {
                    return;
                }
                state.run = run.to_owned();
                state.turn = turn;
                state.text.clear();
            }
            let have = state.text.len() as u64;
            if offset > have {
                return;
            }
            let Ok(skip) = usize::try_from(have - offset) else {
                return;
            };
            match text.get(skip..) {
                Some(rest) if !rest.is_empty() => state.text.push_str(rest),
                _ => return,
            }
        }
        self.changed.send_modify(|n| *n += 1);
    }

    /// The run, the turn and the text so far.
    pub fn snapshot(&self) -> (String, u32, String) {
        let state = self.state();
        (state.run.clone(), state.turn, state.text.clone())
    }

    /// Changes when a piece is added.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
}

/// What the daemon said it holds of the worker's latest turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held(Option<TextHeld>);

impl Held {
    /// Forgets what the daemon holds (it was away, and may hold nothing now).
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// Tells the daemon what it lacks of the tail, from what it said it holds, until it holds all. A daemon that holds another turn is
/// told this one from its start. What the daemon refuses or cannot answer stays unsent: it is told again when the tail changes or
/// the daemon is back.
pub async fn tell(asks: &dyn RunnerAsks, tail: &Tail, held: &mut Held) -> Result<(), AskError> {
    let (run, turn, text) = tail.snapshot();
    if turn == 0 {
        return Ok(());
    }
    let mut from = match &held.0 {
        Some(h) if h.run == run && h.turn == turn => usize::try_from(h.have).unwrap_or(0),
        _ => 0,
    };
    let mut fresh = true;
    loop {
        if from > text.len() || !text.is_char_boundary(from) {
            from = 0;
        }
        let mut to = (from + CHUNK).min(text.len());
        while !text.is_char_boundary(to) {
            to -= 1;
        }
        let answer = asks
            .text(Text {
                run: run.clone(),
                turn,
                offset: from as u64,
                text: text[from..to].to_owned(),
            })
            .await
            .inspect_err(|_| held.forget())?;
        let same = answer.run == run && answer.turn == turn;
        let have = usize::try_from(answer.have).unwrap_or(0);
        held.0 = Some(answer);
        if !same {
            // The daemon holds another turn and has begun ours with what it was told, or none of it.
            if !std::mem::take(&mut fresh) {
                return Ok(());
            }
            from = 0;
            continue;
        }
        if have >= text.len() {
            return Ok(());
        }
        if have <= from && to > from {
            // It took nothing of what was told: the gap is before `from`, which is what it holds.
            if have == from {
                return Ok(());
            }
        }
        from = have;
    }
}

#[cfg(test)]
#[path = "tail.test.rs"]
mod tests;
