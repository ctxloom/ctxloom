//! A run's own stream, as the events its watchers are told (pattern 2 of the
//! messages-only design). `WatchRun` and `GetRun` read the run's stream and
//! nothing else: the hosting thread recorded what the run noticed and how it
//! ended (`RunReported`), the run's turn recorded its answer, a stop is
//! `StopRequested`. A watch is a
//! [`RunTail`] over this log from a sequence, so a daemon that did not host
//! the run, or one restarted, serves it as well, and no thread is parked.
//!
//! Tailing ONE stream is not a list read (CLAUDE.md, the general flow): no
//! projection of every run's events stands between the stream and its
//! watcher; the store's commit signal is only the doorbell, and what a wake
//! costs is a lookup of the run's head, not a read.

use std::sync::{Arc, Mutex, PoisonError};

use angzarr_embedded::angzarr_ports::{tombstone, CommitNotify};
use angzarr_embedded::v1::{event_page, Cover, EventPage};
use angzarr_embedded::{Payload as _, StoreError};
use daemon_application::{BoxFuture, Logged, Read, RunLog, RunTail, STOP_GRACE_MS};
use daemon_proto::v1;
use run_ports::Edge;

use crate::ApiError;

/// The run's stream, read through the daemon's edge, and the store's commit
/// signal as the doorbell.
pub struct StreamRunLog<E> {
    edge: Arc<E>,
    commits: Arc<dyn CommitNotify>,
}

impl<E: Edge + 'static> StreamRunLog<E> {
    pub fn new(edge: Arc<E>, commits: Arc<dyn CommitNotify>) -> StreamRunLog<E> {
        StreamRunLog { edge, commits }
    }
}

/// The run's stream; none for a name that is no run's id.
fn cover_of(run: &str) -> Option<Cover> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    Some(Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    })
}

impl<E: Edge + 'static> RunLog for StreamRunLog<E> {
    // Stateless: every read folds the whole stream from its start, for a
    // reader that keeps no fold between reads (the one-shot's stop follower).
    // A watch uses [`WatchLog`], which keeps its fold and reads the tail.
    fn read<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(async move {
            let Some(cover) = cover_of(run) else {
                return Ok(Read::default());
            };
            let pages = self.edge.events(&cover, 0).await?;
            Ok(told_from(&mut Fold::default(), &pages, from))
        })
    }

    // See [`wait_grown`].
    fn grown<'a>(&'a self, run: &'a str, seen: u64) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(wait_grown(&*self.edge, &*self.commits, run, seen))
    }
}

/// What a read from `from` tells, folding `pages` (the ones `fold` has not
/// seen) into `fold`: the events at or after `from`, how far the stream has
/// grown, and whether the run's end lies before `from`.
fn told_from(fold: &mut Fold, pages: &[EventPage], from: u64) -> Read {
    let told = fold.feed(pages);
    let events = told
        .into_iter()
        .filter(|logged| logged.sequence >= from)
        .collect();
    Read {
        events,
        head: fold.next(),
        over: fold.over(from),
    }
}

// The store's commit signal is armed before the head is asked, so a commit
// between the two ends the wait at once. A commit to any stream wakes the
// wait, which then costs one head lookup and no read. Only a commit ends the
// wait: every write to a run's stream commits through the daemon's one
// store, whose signal carries it, so no timer looks at the head again.
async fn wait_grown<E: Edge>(
    edge: &E,
    commits: &dyn CommitNotify,
    run: &str,
    seen: u64,
) -> Result<(), StoreError> {
    let Some(cover) = cover_of(run) else {
        return std::future::pending().await;
    };
    loop {
        let commit = commits.next_commit();
        if edge.head(&cover).await? > seen {
            return Ok(());
        }
        commit.await;
    }
}

/// A watch's own view of its run's stream: it keeps the fold of the pages it
/// has read, so each read takes only the pages after the last. The fold is
/// this watch's alone (one `WatchLog` per `RunStream`); nothing else reads or
/// writes it.
struct WatchLog<E> {
    edge: Arc<E>,
    commits: Arc<dyn CommitNotify>,
    fold: Mutex<Fold>,
}

impl<E: Edge + 'static> RunLog for WatchLog<E> {
    // A page tells by what the pages before it said, which the fold holds, so
    // a read takes the stream from the fold's next page only. The read
    // happens once per growth the stream is waited past, never while it
    // idles. The fold is updated only once the pages were read: a read that
    // fails leaves it as it was.
    fn read<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(async move {
            let Some(cover) = cover_of(run) else {
                return Ok(Read::default());
            };
            let next = self.fold().next();
            let pages = self.edge.events(&cover, next).await?;
            Ok(told_from(&mut self.fold(), &pages, from))
        })
    }

    fn grown<'a>(&'a self, run: &'a str, seen: u64) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(wait_grown(&*self.edge, &*self.commits, run, seen))
    }
}

impl<E> WatchLog<E> {
    fn fold(&self) -> std::sync::MutexGuard<'_, Fold> {
        self.fold.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A run's watch: the events its stream tells, from a position.
pub struct RunStream(RunTail, Option<daemon_application::Holding>);

impl RunStream {
    pub(crate) fn of<E: Edge + 'static>(
        edge: Arc<E>,
        commits: Arc<dyn CommitNotify>,
        run: &str,
        from: u64,
    ) -> RunStream {
        RunStream(
            RunTail::new(
                Arc::new(WatchLog {
                    edge,
                    commits,
                    fold: Mutex::new(Fold::default()),
                }),
                run,
                from,
            ),
            None,
        )
    }

    /// This watch, the holder it speaks for kept alive until it is dropped.
    pub(crate) fn holding(mut self, holding: Option<daemon_application::Holding>) -> RunStream {
        self.1 = holding;
        self
    }

    /// A watch that tells `events`, each at the sequence of its place, and
    /// ends after the last: what an edge's own test serves.
    pub fn told(events: Vec<v1::RunEvent>) -> RunStream {
        let logged = events
            .into_iter()
            .zip(0..)
            .map(|(event, sequence)| Logged { sequence, event })
            .collect();
        RunStream(RunTail::new(Arc::new(Listed(logged)), "scripted", 0), None)
    }

    /// The next event, awaited: none once the run's end was told. Each
    /// carries the stream sequence it came from, which a client resumes from.
    /// A stream that cannot be read is an error, not the end of the run.
    pub async fn next_event(&mut self) -> Result<Option<v1::RunEvent>, ApiError> {
        let next = self.0.next().await.map_err(|e| ApiError::Failed {
            detail: e.to_string(),
        })?;
        Ok(next.map(|Logged { sequence, event }| v1::RunEvent {
            position: sequence,
            ..event
        }))
    }
}

/// A log that is a list: what [`RunStream::told`] tails.
struct Listed(Vec<Logged>);

impl RunLog for Listed {
    fn read<'a>(&'a self, _: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(async move {
            let head = self.0.last().map_or(0, |logged| logged.sequence + 1);
            let over = self
                .0
                .iter()
                .any(|logged| logged.sequence < from && is_end(&logged.event));
            let events = self
                .0
                .iter()
                .filter(|logged| logged.sequence >= from)
                .cloned()
                .collect();
            Ok(Read { events, head, over })
        })
    }

    fn grown<'a>(&'a self, _: &'a str, _: u64) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(std::future::pending())
    }
}

fn is_end(event: &v1::RunEvent) -> bool {
    matches!(event.event, Some(v1::run_event::Event::End(_)))
}

fn event_of(event: v1::run_event::Event, sequence: u64) -> Logged {
    Logged {
        sequence,
        event: v1::RunEvent {
            event: Some(event),
            position: sequence,
        },
    }
}

/// The events the run's `pages` stand for, each with the sequence of the
/// page it comes from, in order: the whole stream folded at once.
#[cfg(test)]
pub(crate) fn derive(pages: &[EventPage]) -> Vec<Logged> {
    Fold::default().feed(pages)
}

/// What a watch carries between reads so each read takes only the pages
/// after the last it folded: what `derive` knows of the pages before. The
/// notices and end the hosting thread reported, the reply the run's turn
/// answered and a stop asked.
#[derive(Default)]
pub(crate) struct Fold {
    /// The sequence of the next page to read: where the fold has been.
    next: u64,
    answer: String,
    reference: Option<String>,
    /// A terminal session's end waits for what its daemon says after the exit.
    terminal: bool,
    /// Whether a stop was asked of the run: a signal that then ends its engine
    /// is how it was stopped, not a failure.
    stop_asked: bool,
    awaiting: Option<v1::RunEnd>,
    /// The first end told, so a later read knows a position lies past it.
    ended_at: Option<u64>,
}

impl Fold {
    /// The sequence the next page to fold takes.
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    /// Whether an end was told before sequence `from`.
    pub(crate) fn over(&self, from: u64) -> bool {
        self.ended_at.is_some_and(|at| at < from)
    }

    /// Folds `pages` (those from [`Fold::next`] on) and tells what they add.
    /// A tombstone restarts the fold, as it does a whole-stream read: what
    /// the stream told before it is gone.
    pub(crate) fn feed(&mut self, pages: &[EventPage]) -> Vec<Logged> {
        let mut told = Vec::new();
        for page in pages {
            self.next = page.sequence.as_ref().map_or(0, |at| at.sequence) + 1;
            if tombstone::is(page) {
                *self = Fold {
                    next: self.next,
                    ..Fold::default()
                };
                told.clear();
                continue;
            }
            self.page(page, &mut told);
        }
        if let Some(end) = told.iter().find(|logged| is_end(&logged.event)) {
            self.ended_at.get_or_insert(end.sequence);
        }
        told
    }

    fn page(&mut self, page: &EventPage, told: &mut Vec<Logged>) {
        use v1::run_event::Event;
        let Some(event_page::Body::Event(any)) = &page.body else {
            return;
        };
        let Ok(event) = runs::RunEvent::from_any(any) else {
            return;
        };
        let at = page.sequence.as_ref().map_or(0, |at| at.sequence);
        match event {
            runs::RunEvent::RunEnqueued(enqueued) => {
                self.terminal = enqueued.mode == runs::RunMode::Interactive;
                self.reference = enqueued
                    .spec
                    .and_then(|spec| spec.distill)
                    .map(|purpose| purpose.reference);
            }
            runs::RunEvent::TurnConcluded(concluded) => {
                if let runs::TurnConcludedOutcome::Completed(completed) = concluded.outcome {
                    self.answer = completed.answer;
                }
            }
            runs::RunEvent::StopRequested(stop) => {
                self.stop_asked = true;
                told.push(event_of(
                    Event::Stop(v1::RunStop {
                        reason: stop.reason,
                        grace_ms: STOP_GRACE_MS,
                    }),
                    at,
                ));
            }
            runs::RunEvent::DrainRequested(drain) => {
                told.push(event_of(Event::Told(drain.text), at));
            }
            runs::RunEvent::RunEnded(ended) => {
                for notice in &ended.notices {
                    told.push(notice_of(notice, at));
                }
                let end = end_of(&ended, self.stop_asked);
                if self.terminal {
                    self.awaiting = Some(end);
                    return;
                }
                let answered = end.code.is_empty() && end.exit == 0;
                if answered && !self.answer.is_empty() {
                    told.push(event_of(Event::Reply(self.answer.clone()), at));
                }
                // A distill that failed is told as a failed distill; one that answered
                // ends as its run did: its client writes the answer after it.
                match (&self.reference, end.exit) {
                    (Some(reference), exit) if exit != 0 => told.push(event_of(
                        Event::End(crate::distill::failed_end(reference, end)),
                        at,
                    )),
                    _ => told.push(event_of(Event::End(end), at)),
                }
            }
            runs::RunEvent::RunNoticed(noticed) => {
                for notice in &noticed.notices {
                    told.push(notice_of(notice, at));
                }
                if let Some(end) = self.awaiting.take() {
                    told.push(event_of(Event::End(end), at));
                }
            }
            _ => {}
        }
    }
}

fn notice_of(notice: &runs::RunDiagnostic, at: u64) -> Logged {
    event_of(
        v1::run_event::Event::Notice(v1::Notice {
            code: notice.code.clone(),
            args: need_args(&notice.args),
            text: String::new(),
        }),
        at,
    )
}

fn need_args(args: &[runs::DiagnosticArg]) -> Vec<v1::NeedArg> {
    args.iter()
        .map(|arg| v1::NeedArg {
            name: arg.name.clone(),
            value: arg.text.clone(),
        })
        .collect()
}

/// The end a run's `RunEnded` says to its watchers: how its host said it
/// ended (its exit status, code, args and refusals), else, for a run no host
/// diagnosed (a session's, a sweep's), what its cause and exit say: an engine a
/// signal killed failed, unless a stop had been asked (`stop_asked`). Its text
/// is the watcher's own catalog's.
fn end_of(ended: &runs::RunEnded, stop_asked: bool) -> v1::RunEnd {
    let diagnosed = !ended.code.is_empty() || ended.exit_status != 0;
    if let Some(signal) = ended.exit_signal.filter(|_| !diagnosed && !stop_asked) {
        return v1::RunEnd {
            text: String::new(),
            ..run_control::client::end_of(&run_control::RunControlError::EngineKilled { signal })
        };
    }
    let exit = match (diagnosed, ended.cause) {
        (true, _) => ended.exit_status,
        (false, runs::EndCause::RunnerExit) => ended.exit_code.unwrap_or(0).max(0),
        (false, _) => FAILED_EXIT,
    };
    let mut args = need_args(&ended.args);
    // A failure nobody diagnosed says the cause recorded for it, so the
    // person is told what became of the run (the wire has no field for it).
    if !diagnosed && exit != 0 {
        args.extend(cause_word(ended.cause).map(|word| v1::NeedArg {
            name: "cause".to_string(),
            value: word.to_string(),
        }));
    }
    v1::RunEnd {
        exit,
        code: ended.code.clone(),
        args,
        text: String::new(),
        refusals: ended
            .refusals
            .iter()
            .map(|refusal| v1::RunEnd {
                exit: 0,
                code: refusal.code.clone(),
                args: need_args(&refusal.args),
                text: String::new(),
                refusals: Vec::new(),
            })
            .collect(),
    }
}

/// The word a catalog names an end's recorded cause by (`run-control-undiagnosed`);
/// none for a cause that says nothing (a runner's own exit, an unspecified one).
fn cause_word(cause: runs::EndCause) -> Option<&'static str> {
    match cause {
        runs::EndCause::Stopped => Some("stopped"),
        runs::EndCause::RunnerLoss => Some("runner-loss"),
        runs::EndCause::LaunchFailed => Some("launch-failed"),
        runs::EndCause::IdleReaped => Some("idle-reaped"),
        runs::EndCause::Drained => Some("drained"),
        runs::EndCause::DrainInterrupted => Some("drain-interrupted"),
        runs::EndCause::LaunchOrphaned => Some("launch-orphaned"),
        runs::EndCause::RunnerExit => None,
    }
}

/// The exit a run no host diagnosed ends with when it did not exit of its
/// own: ctxloom tried and something broke (32).
const FAILED_EXIT: i32 = 32;

#[cfg(test)]
#[path = "run_log.test.rs"]
mod tests;
