//! A watch is a reader that follows a stream from a position (pattern 2 of
//! the messages-only design): the events it reports are the stream's, read
//! from the next sequence it is owed, never an in-memory list, a callback or
//! a wake channel. A watch is a task, not a parked thread: it waits on the
//! stream's growth (a future), so any number of them hold no blocking thread,
//! and a watch resumed at a position after a restart, or served by a daemon
//! that did not host the run, reports what the stream holds from there, once.
//!
//! This is the seam; [`RunTail`] is its first reader (a run's events), and
//! [`stop_requested`] follows the one event a hosting thread acts on. Both read
//! the run's OWN stream by its sequence, which is the token a client resumes
//! from; neither keeps a list, a callback or a wake channel.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use daemon_proto::v1;

/// One event of a run's stream as a watch reports it: its sequence, and what
/// a `WatchRun` says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Logged {
    pub sequence: u64,
    pub event: v1::RunEvent,
}

/// What a run's stream gives a reader: the events at and after a sequence,
/// and a wait for it to grow. The root's adapter reads the run's stream from
/// the store (its events folded into [`v1::RunEvent`]s); a test's is a vector.
pub trait RunLog: Send + Sync {
    /// The events of `run` at sequence `from` and after, in order. Empty when
    /// the stream holds none yet, or no such run.
    fn read<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, Vec<Logged>>;

    /// Whether `run`'s end lies before sequence `from`: a watch resumed past
    /// the end has nothing to wait for.
    fn over<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, bool>;

    /// Resolves once `run`'s stream holds an event at `from` or after (at
    /// once when it does already). A future: nothing parks a thread on it.
    fn grown<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, ()>;
}

/// A future the log's adapters box.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A watch of one run: the next event it owes, from a position.
pub struct RunTail {
    log: Arc<dyn RunLog>,
    run: String,
    next: u64,
    /// Read from the log, not yet reported.
    owed: VecDeque<Logged>,
    /// The run's end was reported: nothing follows it.
    ended: bool,
}

impl RunTail {
    /// A watch of `run` owing the event at sequence `from` first.
    pub fn new(log: Arc<dyn RunLog>, run: &str, from: u64) -> RunTail {
        RunTail {
            log,
            run: run.to_string(),
            next: from,
            owed: VecDeque::new(),
            ended: false,
        }
    }

    /// The next page this watch owes: the sequence after the last COMPLETE
    /// page it reported, which a client resumes from.
    pub fn position(&self) -> u64 {
        self.next
    }

    /// The next event, waited for without parking a thread; none once the
    /// run's end was reported.
    pub async fn next(&mut self) -> Option<Logged> {
        loop {
            if self.ended {
                return None;
            }
            if let Some(logged) = self.owed.pop_front() {
                // Pages are discrete: the position moves past a page only
                // once all of its events were reported.
                let page_done = self
                    .owed
                    .front()
                    .is_none_or(|following| following.sequence > logged.sequence);
                if page_done {
                    self.next = logged.sequence + 1;
                }
                self.ended = is_end(&logged);
                return Some(logged);
            }
            let read = self.log.read(&self.run, self.next).await;
            if read.is_empty() {
                if self.log.over(&self.run, self.next).await {
                    self.ended = true;
                    continue;
                }
                self.log.grown(&self.run, self.next).await;
            } else {
                self.owed.extend(read);
            }
        }
    }
}

fn is_end(logged: &Logged) -> bool {
    matches!(logged.event.event, Some(v1::run_event::Event::End(_)))
}

/// A one-shot's stop follows its run stream (D4): resolves with the reason
/// of the first stop the stream holds, from `from` on, waiting without a
/// thread for one; none once the run's end was recorded without a stop. The
/// hosting thread asks its engine to stop when this resolves, so no table of
/// stop handles exists, and a stop recorded before the follower started is
/// found all the same.
pub async fn stop_requested(log: &dyn RunLog, run: &str, from: u64) -> Option<String> {
    let mut next = from;
    loop {
        let read = log.read(run, next).await;
        for logged in &read {
            match &logged.event.event {
                Some(v1::run_event::Event::Stop(stop)) => return Some(stop.reason.clone()),
                Some(v1::run_event::Event::End(_)) => return None,
                _ => {}
            }
        }
        match read.last() {
            Some(last) => next = last.sequence + 1,
            None => log.grown(run, next).await,
        }
    }
}

#[cfg(test)]
#[path = "tail.test.rs"]
mod tests;
