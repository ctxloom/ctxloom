//! Gathering what the agent writes before it is recorded. A turn of 60 KB in pieces of twenty bytes is three thousand events, each a
//! transaction, and each later command of the run folds them all; so the body's pieces are gathered here: the first of a turn is
//! recorded at once, and then what came in is recorded together when 4 KiB are gathered, or one second of ctxloom's clock after the
//! first of them came, whichever is first, and at once before the turn's end, before an ask and at the agent's exit.
//! [inferred] The 4 KiB and the second.
//!
//! Reading the agent's output is never held up by a record: a piece is put in the gatherer's memory and, when it is to be recorded,
//! on the queue of one task that records in order; only the moments that must have everything on record wait for that queue to be
//! empty. The daemon is told each piece at once (the tail), apart from what the record holds.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use worker_ports::{Clock, RecordError, RunRecord, Seen};

use crate::{RunFacts, Tail};

/// How many bytes are gathered before they are recorded.
pub const GATHER_BYTES: usize = 4096;
/// How long, by ctxloom's clock, the first gathered piece waits.
pub const GATHER_FOR: Duration = Duration::from_secs(1);

/// What must be on record before it goes on: a moment that has everything the agent wrote before it recorded.
pub trait Flushes: Send + Sync {
    fn flush(&self) -> BoxFuture<'_, ()>;
}

enum Job {
    Piece(String),
    Barrier(oneshot::Sender<()>),
}

#[derive(Default)]
struct State {
    gathered: String,
    /// A piece of this turn was recorded or queued: the next ones are gathered.
    first_sent: bool,
    /// Whether a timer waits to record what is gathered.
    armed: bool,
    /// Turns that ended, which is the ordinal of the turn that runs less one.
    ended: u32,
    /// Bytes of the turn that runs that the tail has been given.
    told: u64,
    /// The task that waits for the second, for a test that moves the clock to wait for it.
    timer: Option<tokio::task::JoinHandle<()>>,
}

/// The record of the body: gathers `Seen::Wrote`, and passes the rest on, after everything gathered.
pub struct Gathering {
    facts: Arc<RunFacts>,
    clock: Arc<dyn Clock>,
    runtime: Handle,
    tail: Arc<Tail>,
    run: String,
    state: Mutex<State>,
    queue: mpsc::UnboundedSender<Job>,
}

impl Gathering {
    /// Gathers for the run `run` whose facts are `facts`; `tail` is told each piece as it comes. Must be made inside the runtime.
    pub fn new(
        facts: Arc<RunFacts>,
        clock: Arc<dyn Clock>,
        runtime: Handle,
        tail: Arc<Tail>,
        run: &str,
    ) -> Arc<Gathering> {
        let (queue, mut jobs) = mpsc::unbounded_channel::<Job>();
        let recording = Arc::clone(&facts);
        runtime.spawn(async move {
            while let Some(job) = jobs.recv().await {
                match job {
                    // A piece that the record refuses is not told again: it would come after those that followed it.
                    Job::Piece(text) => drop(recording.tell(Seen::Wrote { text }).await),
                    Job::Barrier(done) => drop(done.send(())),
                }
            }
        });
        Arc::new(Gathering {
            facts,
            clock,
            runtime,
            tail,
            run: run.to_owned(),
            state: Mutex::new(State::default()),
            queue,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues what is gathered, if anything.
    fn queue_gathered(&self) {
        let text = {
            let mut state = self.state();
            state.armed = false;
            std::mem::take(&mut state.gathered)
        };
        if !text.is_empty() {
            let _ = self.queue.send(Job::Piece(text));
        }
    }

    /// A piece comes: told to the daemon at once, recorded now if it is the first of its turn, else gathered.
    fn wrote(self: &Arc<Self>, text: String) {
        let (first, full, arm) = {
            let mut state = self.state();
            let offset = state.told;
            let ordinal = state.ended + 1;
            if offset + text.len() as u64 <= run::default_run::PIECE_LIMIT as u64 {
                self.tail.put(&self.run, ordinal, offset, &text);
                state.told += text.len() as u64;
            }
            if !state.first_sent {
                state.first_sent = true;
                (Some(text), false, false)
            } else {
                state.gathered.push_str(&text);
                let arm = !std::mem::replace(&mut state.armed, true);
                (None, state.gathered.len() >= GATHER_BYTES, arm)
            }
        };
        if let Some(text) = first {
            let _ = self.queue.send(Job::Piece(text));
        } else if full {
            self.queue_gathered();
        } else if arm {
            // The moment is the clock's now at the first piece, taken here and not in the task.
            let (this, clock) = (Arc::clone(self), Arc::clone(&self.clock));
            let now = clock.now();
            let at = now.checked_add(GATHER_FOR).unwrap_or(now);
            let timer = self.runtime.spawn(async move {
                clock.sleep_until(at).await;
                this.queue_gathered();
            });
            self.state().timer = Some(timer);
        }
    }

    /// Waits for the task that records what was gathered when the second came, if one waits: for a test that has moved the clock.
    pub async fn timer_done(&self) {
        let timer = self.state().timer.take();
        if let Some(timer) = timer {
            let _ = timer.await;
        }
    }

    /// What is queued, and not what is gathered, is on record when this is over: the end of the queue, for a test that moves the clock.
    pub async fn flush_all_queued(&self) {
        let (done, recorded) = oneshot::channel();
        if self.queue.send(Job::Barrier(done)).is_ok() {
            let _ = recorded.await;
        }
    }

    /// Everything gathered is on record when this is over.
    pub async fn flush_all(&self) {
        self.queue_gathered();
        let (done, recorded) = oneshot::channel();
        if self.queue.send(Job::Barrier(done)).is_ok() {
            let _ = recorded.await;
        }
    }
}

impl Flushes for Gathering {
    fn flush(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.flush_all())
    }
}

/// The record of the body is the gatherer's, and the facts of the run are behind it.
pub struct Recording(pub Arc<Gathering>);

impl RunRecord for Recording {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        let gathering = Arc::clone(&self.0);
        Box::pin(async move {
            if let Seen::Wrote { text } = seen {
                gathering.wrote(text);
                return Ok(());
            }
            gathering.flush_all().await;
            let ends_turn = matches!(seen, Seen::TurnEnded { .. });
            let told = gathering.facts.tell(seen).await;
            if ends_turn {
                let mut state = gathering.state();
                state.ended += 1;
                state.first_sent = false;
                state.told = 0;
            }
            told
        })
    }
}
