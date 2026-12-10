//! A run's own stream, as the events its watchers are told (pattern 2 of the
//! messages-only design). `WatchRun` and `GetRun` read the run's stream and
//! nothing else: the hosting thread recorded what the run noticed and how it
//! ended (`RunReported`), the run's turn recorded its answer, a stop is
//! `StopRequested`, and a distill's outcome `DistillWritten`. A watch is a
//! [`RunTail`] over this log from a sequence, so a daemon that did not host
//! the run, or one restarted, serves it as well, and no thread is parked.
//!
//! Tailing ONE stream is not a list read (CLAUDE.md, the general flow): no
//! projection of every run's events stands between the stream and its
//! watcher; the store's commit signal is only the doorbell, and what a wake
//! costs is a lookup of the run's head, not a read.

use std::sync::Arc;

use angzarr_embedded::angzarr_ports::CommitNotify;
use angzarr_embedded::v1::{event_page, Cover, EventPage};
use angzarr_embedded::{Payload as _, StoreError};
use daemon_application::{BoxFuture, Logged, Read, RunLog, RunTail, RECHECK, STOP_GRACE_MS};
use daemon_proto::v1;
use prost::Message as _;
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
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    })
}

impl<E: Edge + 'static> RunLog for StreamRunLog<E> {
    // The whole stream is read, not its tail: what a page tells depends on
    // the pages before it (a reply is the answer an earlier page recorded,
    // an end waits on what follows it), so `derive` folds from the start.
    // The read happens once per growth the stream is waited past, never
    // while it idles.
    fn read<'a>(&'a self, run: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(async move {
            let Some(cover) = cover_of(run) else {
                return Ok(Read::default());
            };
            let pages = self.edge.events(&cover, 0).await?;
            let head = pages.last().map_or(0, |page| page.sequence + 1);
            let told = derive(&pages);
            let over = told
                .iter()
                .any(|logged| logged.sequence < from && is_end(&logged.event));
            let events = told
                .into_iter()
                .filter(|logged| logged.sequence >= from)
                .collect();
            Ok(Read { events, head, over })
        })
    }

    // The store's commit signal is armed before the head is asked, so a
    // commit between the two ends the wait at once. A commit to any stream
    // wakes the wait, which then costs one head lookup and no read. The
    // RECHECK bound is for the commit the signal does not carry: it reaches
    // only commits through this process's store handles, and a commit by
    // another process is never signalled, so the head is looked at again
    // after it.
    fn grown<'a>(&'a self, run: &'a str, seen: u64) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let Some(cover) = cover_of(run) else {
                return std::future::pending().await;
            };
            loop {
                let commit = self.commits.next_commit();
                if self.edge.head(&cover).await? > seen {
                    return Ok(());
                }
                let _ = tokio::time::timeout(RECHECK, commit).await;
            }
        })
    }
}

/// A run's watch: the events its stream tells, from a position.
pub struct RunStream(RunTail);

impl RunStream {
    pub(crate) fn of<E: Edge + 'static>(
        edge: Arc<E>,
        commits: Arc<dyn CommitNotify>,
        run: &str,
        from: u64,
    ) -> RunStream {
        RunStream(RunTail::new(
            Arc::new(StreamRunLog::new(edge, commits)),
            run,
            from,
        ))
    }

    /// A watch that tells `events`, each at the sequence of its place, and
    /// ends after the last: what an edge's own test serves.
    pub fn told(events: Vec<v1::RunEvent>) -> RunStream {
        let logged = events
            .into_iter()
            .zip(0..)
            .map(|(event, sequence)| Logged { sequence, event })
            .collect();
        RunStream(RunTail::new(Arc::new(Listed(logged)), "scripted", 0))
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
/// page it comes from, in order. The notices and end the hosting thread
/// reported, the reply the run's turn answered, a stop asked, and for a
/// distill's run the end held until what its answer came to is recorded.
pub(crate) fn derive(pages: &[EventPage]) -> Vec<Logged> {
    use v1::run_event::Event;
    let mut told = Vec::new();
    let mut answer = String::new();
    let mut reference: Option<String> = None;
    let mut held: Option<v1::RunEnd> = None;
    let mut written: Option<runs::DistillWritten> = None;
    // A terminal session's end waits for what its daemon says after the exit.
    let mut terminal = false;
    let mut awaiting: Option<v1::RunEnd> = None;
    for page in run_ports::since_closed(pages) {
        let Some(event_page::Body::Event(any)) = &page.body else {
            continue;
        };
        let Ok(event) = runs::RunEvent::from_any(any) else {
            continue;
        };
        let at = page.sequence;
        match event {
            runs::RunEvent::RunEnqueued(enqueued) => {
                terminal = enqueued.mode == runs::RunMode::Interactive;
                reference = enqueued
                    .spec
                    .and_then(|spec| spec.distill)
                    .map(|purpose| purpose.reference);
            }
            runs::RunEvent::TurnCompletedRecorded(completed) => answer = completed.answer,
            runs::RunEvent::StopRequested(stop) => told.push(event_of(
                Event::Stop(v1::RunStop {
                    reason: stop.reason,
                    grace_ms: STOP_GRACE_MS,
                }),
                at,
            )),
            runs::RunEvent::HolderNotified(notified) => {
                told.push(event_of(Event::Told(notified.text), at));
            }
            runs::RunEvent::RunEnded(ended) => {
                for notice in &ended.notices {
                    told.push(event_of(
                        Event::Notice(v1::Notice {
                            code: notice.code.clone(),
                            args: need_args(&notice.args),
                            text: String::new(),
                        }),
                        at,
                    ));
                }
                let end = end_of(&ended);
                if terminal {
                    awaiting = Some(end);
                    continue;
                }
                let answered = end.code.is_empty() && end.exit == 0;
                if answered && !answer.is_empty() {
                    told.push(event_of(Event::Reply(answer.clone()), at));
                }
                match (&reference, end.exit) {
                    (Some(_), 0) => match written.take() {
                        // The policy recorded what the answer came to before
                        // the run ended: the two are told now.
                        Some(written) => told.extend(outcome(written, end, at)),
                        None => held = Some(end),
                    },
                    (Some(reference), _) => told.push(event_of(
                        Event::End(crate::distill::failed_end(reference, end)),
                        at,
                    )),
                    (None, _) => told.push(event_of(Event::End(end), at)),
                }
            }
            runs::RunEvent::RunNoticed(noticed) => {
                for notice in &noticed.notices {
                    told.push(event_of(
                        Event::Notice(v1::Notice {
                            code: notice.code.clone(),
                            args: need_args(&notice.args),
                            text: String::new(),
                        }),
                        at,
                    ));
                }
                if let Some(end) = awaiting.take() {
                    told.push(event_of(Event::End(end), at));
                }
            }
            runs::RunEvent::DistillWritten(done) => match held.take() {
                Some(run_end) => told.extend(outcome(done, run_end, at)),
                None => written = Some(done),
            },
            _ => {}
        }
    }
    told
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
/// diagnosed (a session's, a sweep's), what its cause and exit say. Its text
/// is the watcher's own catalog's.
fn end_of(ended: &runs::RunEnded) -> v1::RunEnd {
    let diagnosed = !ended.code.is_empty() || ended.exit_status != 0;
    let exit = match (diagnosed, ended.cause) {
        (true, _) => ended.exit_status,
        (false, runs::EndCause::RunnerExit) => ended.exit_code.unwrap_or(0).max(0),
        (false, _) => FAILED_EXIT,
    };
    v1::RunEnd {
        exit,
        code: ended.code.clone(),
        args: need_args(&ended.args),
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

/// The exit a run no host diagnosed ends with when it did not exit of its
/// own: ctxloom tried and something broke (32).
const FAILED_EXIT: i32 = 32;

/// The notices a distill's write said, then the end it came to (the run's own
/// when it was written), at sequence `at`.
fn outcome(written: runs::DistillWritten, run_end: v1::RunEnd, at: u64) -> Vec<Logged> {
    use v1::run_event::Event;
    let mut told: Vec<Logged> = written
        .notices
        .iter()
        .filter_map(|notice| v1::Notice::decode(notice.as_slice()).ok())
        .map(|notice| event_of(Event::Notice(notice), at))
        .collect();
    let end = match written.end.is_empty() {
        true => run_end,
        false => v1::RunEnd::decode(written.end.as_slice()).unwrap_or(run_end),
    };
    told.push(event_of(Event::End(end), at));
    told
}

#[cfg(test)]
#[path = "run_log.test.rs"]
mod tests;
