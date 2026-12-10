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
use std::time::Duration;

use angzarr_embedded::StoreError;
use daemon_proto::v1;

/// One event of a run's stream as a watch reports it: its sequence, and what
/// a `WatchRun` says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Logged {
    pub sequence: u64,
    pub event: v1::RunEvent,
}

/// What one read of a run's stream gave: the events at and after the
/// position asked, how far the stream had grown when it was read, and
/// whether the run's end lies before that position.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub events: Vec<Logged>,
    /// The sequence the stream's next page will take at the time of the read.
    /// A reader that has seen everything up to it waits for the stream's head
    /// to pass it ([`RunLog::grown`]), and reads nothing meanwhile.
    pub head: u64,
    /// The run's end was told before the position asked: a watch resumed past
    /// the end has nothing to wait for.
    pub over: bool,
}

/// What a run's stream gives a reader: the events at and after a sequence,
/// and a wait for it to grow. The root's adapter reads the run's stream from
/// the store (its events folded into [`v1::RunEvent`]s); a test's is a vector.
/// A store that cannot be read fails the call: nothing here turns it into an
/// empty stream.
pub trait RunLog: Send + Sync {
    /// The events of `run` at sequence `from` and after, in order. None when
    /// the stream holds none yet, or no such run.
    fn read<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>>;

    /// Resolves once `run`'s stream has grown past `seen` (a [`Read::head`]),
    /// at once when it has already. A future: nothing parks a thread on it,
    /// and it reads no page.
    fn grown<'a>(&'a self, run: &'a str, seen: u64) -> BoxFuture<'a, Result<(), StoreError>>;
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
    /// The head of the stream at the last read, while what that read gave is
    /// not yet waited past: the next read waits for the stream to outgrow it.
    seen: Option<u64>,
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
            seen: None,
            ended: false,
        }
    }

    /// The next page this watch owes: the sequence after the last COMPLETE
    /// page it reported, which a client resumes from.
    pub fn position(&self) -> u64 {
        self.next
    }

    /// The next event, waited for without parking a thread; none once the
    /// run's end was reported. A stream that cannot be read is an error.
    pub async fn next(&mut self) -> Result<Option<Logged>, StoreError> {
        loop {
            if self.ended {
                return Ok(None);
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
                return Ok(Some(logged));
            }
            if let Some(seen) = self.seen {
                self.log.grown(&self.run, seen).await?;
                self.seen = None;
            }
            let read = self.log.read(&self.run, self.next).await?;
            if read.events.is_empty() && read.over {
                self.ended = true;
                continue;
            }
            self.seen = Some(read.head);
            self.owed.extend(read.events);
        }
    }
}

fn is_end(logged: &Logged) -> bool {
    matches!(logged.event.event, Some(v1::run_event::Event::End(_)))
}

/// A pause the follower waits in between two tries of a failing read.
pub type Sleeper = Arc<dyn Fn(Duration) -> BoxFuture<'static, ()> + Send + Sync>;

/// How a follower treats a read that fails: store errors here are usually
/// transient (SQLite busy or locked), so it tries again a few times, waiting
/// a little longer each time, and only a read that failed every one of its
/// consecutive tries is an error.
#[derive(Clone)]
pub struct Retry {
    attempts: u32,
    pause: Duration,
    sleep: Option<Sleeper>,
}

impl Retry {
    /// The first failure is the error.
    pub fn never() -> Retry {
        Retry {
            attempts: 1,
            pause: Duration::ZERO,
            sleep: None,
        }
    }

    /// `attempts` consecutive failures are the error; the wait after the
    /// n-th failure is `n * pause`, in `sleep`.
    pub fn bounded(attempts: u32, pause: Duration, sleep: Sleeper) -> Retry {
        Retry {
            attempts: attempts.max(1),
            pause,
            sleep: Some(sleep),
        }
    }

    /// `op`, tried again after a failure until `attempts` in a row failed.
    async fn tried<T, Fut: Future<Output = Result<T, StoreError>>>(
        &self,
        mut op: impl FnMut() -> Fut,
    ) -> Result<T, StoreError> {
        let mut failed = 0;
        loop {
            match op().await {
                Ok(done) => return Ok(done),
                Err(error) => {
                    failed += 1;
                    if failed >= self.attempts {
                        return Err(error);
                    }
                    if let Some(sleep) = &self.sleep {
                        sleep(self.pause * failed).await;
                    }
                }
            }
        }
    }
}

/// The reason a stop records when the store could not be read to follow the
/// run's own stop: it says the store failed, and how.
pub fn unreadable_reason(error: &StoreError) -> String {
    format!("store-unreadable: {error}")
}

/// A one-shot's stop follows its run stream (D4): resolves with the reason
/// of the first stop the stream holds, from `from` on, waiting without a
/// thread for one; none once the run's end was recorded without a stop. The
/// hosting thread asks its engine to stop when this resolves, so no table of
/// stop handles exists, and a stop recorded before the follower started is
/// found all the same. A stream that cannot be read is an error, never a
/// run with no stop.
pub async fn stop_requested(
    log: &dyn RunLog,
    run: &str,
    from: u64,
    retry: &Retry,
) -> Result<Option<String>, StoreError> {
    let mut next = from;
    loop {
        let read = retry.tried(|| log.read(run, next)).await?;
        for logged in &read.events {
            match &logged.event.event {
                Some(v1::run_event::Event::Stop(stop)) => return Ok(Some(stop.reason.clone())),
                Some(v1::run_event::Event::End(_)) => return Ok(None),
                _ => {}
            }
        }
        if read.over {
            return Ok(None);
        }
        if let Some(last) = read.events.last() {
            next = last.sequence + 1;
        }
        retry.tried(|| log.grown(run, read.head)).await?;
    }
}

#[cfg(test)]
#[path = "tail.test.rs"]
mod tests;
